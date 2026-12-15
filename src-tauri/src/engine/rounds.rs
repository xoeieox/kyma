//! Rounds (D-176): the universal primitives a turn-based mod builds on.
//! Initiative order, whose turn it is and when a round turns
//! over, the declare-then-resolve phases, and conditions that last until the
//! holder acts again. No attacks, sheets or attributes here; those are the
//! combat mod's, and a pack's numbers fill them in.

/// Initiative order: highest `score` first; on a tie, those `behind` go after
/// the rest. Otherwise the order they came in.
pub fn order<'a, T>(items: &'a [T], score: impl Fn(&T) -> i32, behind: impl Fn(&T) -> bool) -> Vec<&'a T> {
    let mut out: Vec<&T> = items.iter().collect();
    out.sort_by(|a, b| score(b).cmp(&score(a)).then(behind(a).cmp(&behind(b))));
    out
}

/// Pass the turn to the next one in `order` still `standing`. A full lap
/// starts a new round; the answer says whether one did. With nobody
/// standing, it goes round once and stops.
pub fn advance(order: &[String], turn: &mut usize, round: &mut u32, standing: impl Fn(&str) -> bool) -> bool {
    let mut lapped = false;
    for _ in 0..order.len() {
        *turn += 1;
        if *turn >= order.len() {
            *turn = 0;
            *round += 1;
            lapped = true;
        }
        if standing(&order[*turn]) {
            break;
        }
    }
    lapped
}

/// What a declare-then-resolve round waits on (D-138): `declare` while those
/// the model decides still have no intent, `choose` while the player's do,
/// then `resolve`; `None` once it is over.
pub fn phase(active: bool, others_undeclared: bool, mine_undeclared: bool) -> Option<&'static str> {
    if !active {
        None
    } else if others_undeclared {
        Some("declare")
    } else if mine_undeclared {
        Some("choose")
    } else {
        Some("resolve")
    }
}

/// The holder acted: conditions that lasted until then lapse, `lasting` stay.
pub fn lapse(conditions: &mut Vec<String>, lasting: &[&str]) {
    conditions.retain(|c| lasting.contains(&c.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lap_is_a_round_and_the_fallen_are_skipped() {
        let order: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let (mut turn, mut round) = (0, 1);
        assert!(!advance(&order, &mut turn, &mut round, |id| id != "b"));
        assert_eq!((turn, round), (2, 1), "b is down, so c");
        assert!(advance(&order, &mut turn, &mut round, |_| true));
        assert_eq!((turn, round), (0, 2));
    }

    #[test]
    fn order_is_highest_first_and_ties_go_to_those_not_behind() {
        let xs = [("orc", 12, true), ("ada", 12, false), ("bo", 15, false)];
        let o: Vec<&str> = order(&xs, |x| x.1, |x| x.2).iter().map(|x| x.0).collect();
        assert_eq!(o, ["bo", "ada", "orc"]);
    }

}
