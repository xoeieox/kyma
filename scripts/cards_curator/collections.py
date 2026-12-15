"""Collections (spec §3 collections + §3.3 posture; DoD-7).

create / populate / list - and the §3.3 posture is enforced IN CODE: an
`undeclared` consent_state (which is every card forever in v0) permits personal
viewing and proposing for this one user, and permits NOTHING that leaves the
local store. So:

  * exports / shares / public listing are refused with a gate failure, not
    silently emptied;
  * membership requires a vetted card (quarantined cards never appear on a
    propose surface, so they never enter a collection either);
  * membership ids are verified against the store - no invented card ids.

If a future feature needs anything beyond local-only, that is a new Erah
ruling, not code (§3.3). The share posture itself is an [... Erah] open slot
(§7) and stays visibly empty.
"""
import json

from . import gates


def create(store, name, created_by=gates.USER_TAGGER):
    cid = store.create_collection(name, created_by=created_by)
    store.history_add("collections", "collection_create",
                      payload={"collection_id": cid, "name": name,
                               "created_by": created_by, "share_state": "local-only"})
    return gates.made_with({"created": cid, "name": name, "share_state": "local-only"})


def populate(store, collection_id, card_ids, added_by=gates.USER_TAGGER):
    """Add vetted cards by id. Refusals are reported, never swallowed."""
    added, refused = [], []
    for cid in card_ids:
        try:
            store.add_to_collection(collection_id, int(cid), added_by)
            added.append(int(cid))
        except gates.GateFailure as e:
            refused.append({"id": cid, "why": f"{e.gate}: {e.reason}"})
        except KeyError as e:
            refused.append({"id": cid, "why": f"no such card id ({e})"})
        except ValueError as e:
            refused.append({"id": cid, "why": str(e)})
    store.history_add("collections", "collection_populate",
                      payload={"collection_id": collection_id, "added": added,
                               "refused": refused, "added_by": added_by})
    return gates.made_with({"collection_id": collection_id, "added": added,
                            "refused": refused})


def listing(store, collection_id=None):
    """Local presentation for the one seat. Returns the collection(s) with
    display-layer card views only."""
    if collection_id is None:
        cols = store.collections()
        store.history_add("collections", "collection_list",
                          payload={"all": True, "n": len(cols)})
        return gates.made_with({"collections": cols})
    c = store.list_collection(collection_id)
    if c is None:
        return gates.made_with({"error": f"no collection {collection_id}"})
    store.history_add("collections", "collection_list",
                      payload={"collection_id": collection_id, "items": len(c["items"])})
    return gates.made_with({"collection": c})


def export_or_share(store, collection_id, destination=None):
    """§3.3: refuse. `undeclared` consent governs USE/REDISTRIBUTION, and in v0
    nothing in the chain grants anything. No export, no share, no mirror, no
    public listing surface - the open slot is Erah's pen (§7), never ours."""
    c = store.list_collection(collection_id)
    if c is None:
        raise gates.GateFailure("collections/unknown", f"no collection {collection_id}")
    states = set()
    for it in c["items"]:
        card = store.get_card(it["card_id"])
        if card:
            states.add(card["consent_state"])
    raise gates.GateFailure(
        "consent/undeclared",
        f"collection {collection_id} holds consent_state={sorted(states) or ['(empty)']} - "
        f"v0 permits personal curation and viewing ONLY; redistribution, republication, "
        f"public mirroring and sharing beyond the local store are blocked by the §3.3 "
        f"posture. A grant is a human ruling (S20), never code. [... Erah] share posture "
        f"is an open slot")
