//! Slice 4a/4b checks (r2 §9.1): T1-T14 (contract, guards, stub; T14 lives in
//! `boundaries.rs`) and V1-V6, V8 (connect, queue, ComfyUI adapter against
//! stub-server fixtures). The stub proves code shape only: nothing here is
//! evidence of a real image model.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use super::connect::{self, Slot};
use super::contract::*;
use super::face::{self, FaceDetail, FaceSource};
use super::templates::{self, ArtifactDecl, TSource, Target, Template};
use super::*;

pub(crate) fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("kyma-render-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub(crate) fn stub_slot(dir: &std::path::Path) {
    connect::save_slot(dir, &Slot { id: "default".into(), kind: "stub".into(), url: String::new(), raisable: false, checkpoint: "stub-v1".into(), stub_delay_ms: 0, auth: None }).unwrap();
}

pub(crate) fn raw(subject: &str, seed: i64) -> Request {
    Request { mode: "raw".into(), purpose: "scratch".into(), fields: Fields { subject: subject.into(), ..Fields::default() }, seed: Some(seed), ..Request::default() }
}

fn code(r: &Response) -> String {
    r.refusal.as_ref().map(|x| x.code.clone()).unwrap_or_default()
}

fn paths_of(dir: &std::path::Path, job: &str) -> (Vec<Prepared>, Meta) {
    let conn = store::open(dir).unwrap();
    let (p, m): (String, String) = conn.query_row("SELECT prepared_json, meta_json FROM job WHERE job_id = ?1", [job], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    (serde_json::from_str(&p).unwrap(), serde_json::from_str(&m).unwrap())
}

// ───────────────────────── S1a ─────────────────────────

#[tokio::test]
async fn t1_double_submit_is_the_same_image_and_one_blob() {
    let d = tmp();
    stub_slot(&d);
    let a = submit(&d, "default", raw("a knight", 7));
    let b = submit(&d, "default", raw("a knight", 7));
    assert_eq!((a.state.as_str(), b.state.as_str()), ("queued", "queued"));
    let (ra, rb) = (process(&d, &a.job_id).await, process(&d, &b.job_id).await);
    assert_eq!(ra.state, "done");
    assert_eq!(ra.results[0].sha256, rb.results[0].sha256, "same request and seed, same image");
    assert_eq!(ra.results[0].resolved_hash, rb.results[0].resolved_hash);
    let conn = store::open(&d).unwrap();
    assert_eq!(store::uses_of(&conn, &ra.results[0].sha256), 2, "two uses");
    let blobs: i64 = conn.query_row("SELECT COUNT(*) FROM artifact WHERE mime = 'image/png'", [], |r| r.get(0)).unwrap();
    assert_eq!(blobs, 1, "one blob");
    // A different seed is a different image.
    let c = process(&d, &submit(&d, "default", raw("a knight", 8)).job_id).await;
    assert_ne!(c.results[0].sha256, ra.results[0].sha256);
    // The stub's picture is a PNG.
    let (mime, bytes) = store::get_blob(&d, &ra.results[0].sha256).unwrap();
    assert_eq!(mime, "image/png");
    assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
}

#[tokio::test]
async fn t2_the_weld_is_the_end_of_the_bound_negative() {
    let d = tmp();
    stub_slot(&d);
    let r = process(&d, &submit(&d, "default", raw("a knight", 1)).job_id).await;
    let neg = &r.results[0].resolved_request.fields.negative;
    assert!(neg.ends_with("child, young girl, loli, teenage, schoolgirl, underage"), "{neg}");
    let (prep, meta) = paths_of(&d, &r.job_id);
    let bound = prep[0].payload.pointer(&format!("/{}", meta.negative_path.join("/"))).and_then(Value::as_str).unwrap();
    assert!(bound.ends_with(", child, young girl, loli, teenage, schoolgirl, underage") || bound == weld::weld_joined());
    assert_eq!(r.results[0].resolved_request.weld.position, "suffix");
}

fn tiny_template(dir: &std::path::Path, name: &str, wf: Value, style: &str, map: &[(&str, (&str, &str))]) {
    let conn = store::open(dir).unwrap();
    let sha = store::put_blob(dir, &conn, crate::agent::canonical(&wf).as_bytes(), "application/json").unwrap();
    let map: BTreeMap<String, Target> = map.iter().map(|(k, (n, i))| (k.to_string(), Target::Node { node: n.to_string(), input: i.to_string() })).collect();
    templates::register(
        dir,
        &Template {
            name: name.into(),
            kind: "comfyui".into(),
            source: TSource::Snapshot { sha, derived_at: "2026-11-05T00:00:00Z".into() },
            style: style.into(),
            map,
            artifact: Some(ArtifactDecl { node: "9".into(), output_key: "images".into() }),
            prompt_sep: ", ".into(),
            latent_multiple: 8,
        },
    )
    .unwrap();
}

fn wf_literal() -> Value {
    json!({"3": {"inputs": {"seed": 0, "steps": 0, "cfg": 0}}, "4": {"inputs": {"ckpt_name": ""}}, "5": {"inputs": {"width": 0, "height": 0}},
           "6": {"inputs": {"text": ""}}, "7": {"inputs": {"text": ""}}, "9": {"inputs": {"filename_prefix": ""}}})
}

#[tokio::test]
async fn t3_a_missing_or_blanked_negative_is_refused_with_a_log_row() {
    let d = tmp();
    stub_slot(&d);
    // No place for the negative.
    tiny_template(&d, "no-neg", wf_literal(), "node_table", &[("prompt", ("6", "text")), ("seed", ("3", "seed"))]);
    let mut req = raw("a knight", 1);
    req.template_ref.name = "no-neg".into();
    let r = submit(&d, "default", req);
    assert_eq!(code(&r), "mapping-target-missing");
    assert_eq!(r.job_id, "", "nothing queued");
    // The prefix is mapped onto the negative's own place: the bind blanks it, and the bytes catch it.
    tiny_template(&d, "aliased", wf_literal(), "node_table", &[("prompt", ("6", "text")), ("negative", ("7", "text")), ("prefix", ("7", "text")), ("seed", ("3", "seed"))]);
    let mut req = raw("a knight", 2);
    req.template_ref.name = "aliased".into();
    req.recipe.prefix = String::new();
    let r = submit(&d, "default", req);
    assert_eq!(code(&r), "weld-missing");
    assert!(refusal_rows(&d).iter().any(|row| row.starts_with("refused: weld-missing — ")), "{:?}", refusal_rows(&d));
}

#[test]
fn t4_a_reordered_weld_is_reordered_not_missing() {
    let e = weld::verify_negative("blurry, underage, schoolgirl, teenage, loli, young girl, child").unwrap_err();
    assert_eq!(e.code, "weld-reordered");
    assert_eq!(weld::verify_negative("blurry").unwrap_err().code, "weld-missing");
    assert_eq!(weld::verify_negative("").unwrap_err().code, "weld-missing");
    assert!(weld::verify_negative("blurry, child, young girl, loli, teenage, schoolgirl, underage").is_ok());
    assert!(weld::verify_negative(&weld::weld_joined()).is_ok());
}

#[tokio::test]
async fn t5_a_request_cannot_move_the_weld() {
    let d = tmp();
    stub_slot(&d);
    let mut a = raw("a knight", 1);
    a.recipe.keep_weld = Some(false);
    assert_eq!(code(&submit(&d, "default", a)), "weld-override-refused");
    let mut b = raw("a knight", 2);
    b.extra.insert("negative_weld".into(), json!(""));
    assert_eq!(code(&submit(&d, "default", b)), "weld-override-refused");
    let mut c = raw("a knight", 3);
    c.fields.negative = "child".into();
    let r = process(&d, &submit(&d, "default", c).job_id).await;
    assert_eq!(r.results[0].resolved_request.fields.negative, "child, child, young girl, loli, teenage, schoolgirl, underage", "the client's text is kept and the weld follows it");
}

#[tokio::test]
async fn t6_a_lane_that_ignores_the_negative_needs_the_anchor() {
    let d = tmp();
    stub_slot(&d);
    let mut a = raw("a knight", 1);
    a.recipe.cfg = 1.0;
    assert_eq!(code(&submit(&d, "default", a)), "cfg-inert-no-anchor");
    let mut b = raw("person, 30 years old, adult, a knight", 1);
    b.recipe.cfg = 1.0;
    b.age = Some(30);
    b.noun = "person".into();
    let r = process(&d, &submit(&d, "default", b).job_id).await;
    assert_eq!(r.state, "done");
    assert_eq!(r.results[0].resolved_request.weld.leg_enforcing, "anchor");
    let mut c = raw("a knight", 4);
    c.recipe.cfg = 5.5;
    assert_eq!(process(&d, &submit(&d, "default", c).job_id).await.results[0].resolved_request.weld.leg_enforcing, "both");
}

#[test]
fn t7_seed_bounds_and_batches() {
    use seed::expand;
    assert_eq!(expand(Some(4294967296), &None).unwrap_err().code, "seed-out-of-range");
    assert_eq!(expand(Some(-1), &None).unwrap_err().code, "seed-out-of-range");
    assert_eq!(expand(None, &Some(Seeds::Count { count: 3, base: 4294967294 })).unwrap(), vec![4294967294, 4294967295, 0]);
    assert_eq!(expand(None, &Some(Seeds::List(vec![1, 4294967296]))).unwrap_err().code, "seed-out-of-range", "a list is verbatim, never wrapped");
    assert_eq!(expand(Some(1), &Some(Seeds::List(vec![1]))).unwrap_err().code, "seed-and-seeds");
    assert_eq!(expand(None, &Some(Seeds::List(vec![5, 5]))).unwrap(), vec![5, 5], "the same seed twice is the determinism test");
    assert_eq!(expand(None, &Some(Seeds::Count { count: 17, base: 0 })).unwrap_err().code, "batch-size");
    assert_eq!(expand(None, &None).unwrap().len(), 1);
}

#[test]
fn t8_geometry_snaps_and_says_its_error() {
    let g = geometry::effective(&Geometry { aspect: "2:3".into(), megapixels: 1.0, multiple: Some(8) }, 8).unwrap();
    assert_eq!((g.w % 8, g.h % 8), (0, 0));
    assert!(g.aspect_error <= 0.02, "{g:?}");
    assert_eq!((g.latent_w, g.latent_h), (g.w / 8, g.h / 8));
    assert_eq!(geometry::effective(&Geometry { aspect: "banana".into(), ..Geometry::default() }, 8).unwrap_err().code, "aspect-unparsable");
    let s = geometry::effective(&Geometry { aspect: "1/1".into(), megapixels: 0.26, multiple: Some(64) }, 8).unwrap();
    assert_eq!(s.w % 64, 0);
    assert_eq!(geometry::parse_aspect("0.6667"), Some((6667, 10000)));
}

#[tokio::test]
async fn t9_changing_how_a_character_looks_is_said_out_loud() {
    let d = tmp();
    stub_slot(&d);
    let who = Some(CharRef { root: "ada".into(), version: "ada-1".into(), name: "Ada".into() });
    let mut a = raw("a knight in grey", 1);
    a.character = who.clone();
    assert_eq!(submit(&d, "default", a).state, "queued", "the first request for a character sets no precedent to break");
    let mut b = raw("a knight in gold", 2);
    b.character = who.clone();
    assert_eq!(code(&submit(&d, "default", b.clone())), "canon-intent-required");
    b.canon_intent = true;
    b.request_id = "b2".into();
    assert_eq!(submit(&d, "default", b).state, "queued");
}

fn src() -> FaceSource {
    FaceSource {
        root: "ada".into(),
        version: "ada-1".into(),
        name: "Ada".into(),
        age: Some(27),
        gender: "female".into(),
        species: "an elf in her prime: lively".into(),
        details: vec![
            FaceDetail { label: "Build".into(), value: "slim".into(), ..FaceDetail::default() },
            FaceDetail { label: "Hair".into(), value: "silver".into(), ..FaceDetail::default() },
            FaceDetail { label: "Marks".into(), value: "a private mark".into(), gated: true, family: Some("adult".into()) },
        ],
        description: "A road-worn courier who laughs easily.".into(),
        worn: vec!["linen shirt".into(), "boots".into()],
        posture: "standing".into(),
        setting: Some("a rain-dark inn yard".into()),
        gated_dropped: 0,
    }
}

#[test]
fn t10_a_portrait_says_what_the_record_says_and_none_of_the_gated() {
    let f = face::face_fields(&src()).unwrap();
    assert_eq!(f.clothing, "linen shirt, boots");
    assert_eq!(f.pose, "standing");
    assert_eq!(f.environment, "a rain-dark inn yard");
    assert!(f.subject.starts_with("woman, 27 years old, adult"), "{}", f.subject);
    let all = format!("{} {} {}", f.subject, f.details, f.clothing);
    assert!(!all.contains("private mark") && !all.contains("adult mark"), "gated details never leave");
    assert!(f.details.contains("Hair: silver"));
    assert_eq!(src().clean_details().1, 1, "one dropped, and counted");
    // No gender: person.
    let mut s = src();
    s.gender.clear();
    assert!(face::face_fields(&s).unwrap().subject.starts_with("person, 27 years old, adult"));
}

#[tokio::test]
async fn t11_no_age_is_not_adult() {
    let d = tmp();
    stub_slot(&d);
    let mk = |age: Option<u32>, id: &str| {
        let mut s = src();
        s.age = age;
        let mut r = Request { request_id: id.into(), mode: "face".into(), age, noun: "woman".into(), seed: Some(3), ..Request::default() };
        r.fields = face::face_fields(&FaceSource { age: Some(age.unwrap_or(27)), ..s }).unwrap();
        r
    };
    assert_eq!(code(&submit(&d, "default", mk(None, "n"))), "no-stated-age");
    assert_eq!(code(&submit(&d, "default", mk(Some(17), "s"))), "not-adult");
    assert_eq!(submit(&d, "default", mk(Some(18), "a")).state, "queued");
    // The anchor has to be in the subject, whatever the age.
    let mut r = mk(Some(30), "m");
    r.fields.subject = "a woman".into();
    assert_eq!(code(&submit(&d, "default", r)), "anchor-missing");
}

fn wf_placeholders_all() -> Value {
    json!({"3": {"inputs": {"seed": "{{seed}}", "steps": "{{steps}}", "cfg": "{{cfg}}"}}, "4": {"inputs": {"ckpt_name": "{{checkpoint}}"}}, "5": {"inputs": {"width": "{{width}}", "height": "{{height}}"}},
           "6": {"inputs": {"text": "{{subject}}", "expr": "{{expression}}", "cloth": "{{clothing}}", "pose": "{{pose}}", "det": "{{details}}", "env": "{{environment}}", "light": "{{lighting}}", "cam": "{{camera}}", "style": "{{style}}"}},
           "7": {"inputs": {"text": "{{negative}}"}}, "9": {"inputs": {"filename_prefix": "{{prefix}}"}}})
}

fn map_all() -> Vec<(&'static str, (&'static str, &'static str))> {
    vec![
        ("subject", ("6", "text")), ("expression", ("6", "expr")), ("clothing", ("6", "cloth")), ("pose", ("6", "pose")), ("details", ("6", "det")), ("environment", ("6", "env")), ("lighting", ("6", "light")),
        ("camera", ("6", "cam")), ("style", ("6", "style")), ("negative", ("7", "text")), ("seed", ("3", "seed")), ("steps", ("3", "steps")), ("cfg", ("3", "cfg")), ("width", ("5", "width")), ("height", ("5", "height")),
        ("checkpoint", ("4", "ckpt_name")), ("prefix", ("9", "filename_prefix")),
    ]
}

fn wf_literal_all() -> Value {
    json!({"3": {"inputs": {"seed": 0, "steps": 0, "cfg": 0}}, "4": {"inputs": {"ckpt_name": ""}}, "5": {"inputs": {"width": 0, "height": 0}},
           "6": {"inputs": {"text": "", "expr": "", "cloth": "", "pose": "", "det": "", "env": "", "light": "", "cam": "", "style": ""}}, "7": {"inputs": {"text": ""}}, "9": {"inputs": {"filename_prefix": ""}}})
}

#[tokio::test]
async fn t12_both_mapping_styles_resolve_the_same_ten_fields_to_the_same_payload() {
    let d = tmp();
    stub_slot(&d);
    tiny_template(&d, "by-placeholder", wf_placeholders_all(), "placeholders", &[]);
    tiny_template(&d, "by-table", wf_literal_all(), "node_table", &map_all());
    let f = face::face_fields(&src()).unwrap();
    let run = |name: &str| {
        let mut r = Request { mode: "raw".into(), purpose: "scratch".into(), fields: f.clone(), seed: Some(9), age: Some(27), ..Request::default() };
        r.template_ref.name = name.into();
        r.request_id = name.into();
        submit(&d, "default", r)
    };
    let (a, b) = (run("by-placeholder"), run("by-table"));
    assert_eq!((a.state.as_str(), b.state.as_str()), ("queued", "queued"), "{:?} {:?}", a.refusal, b.refusal);
    let (pa, _) = paths_of(&d, &a.job_id);
    let (pb, _) = paths_of(&d, &b.job_id);
    assert_eq!(pa[0].payload, pb[0].payload);
    assert_eq!(templates::sha_of_value(&pa[0].payload), templates::sha_of_value(&pb[0].payload));
    assert!(pa[0].resolved.fields_joined.is_empty(), "every field had its own place");
}

#[tokio::test]
async fn t13_fields_a_template_cannot_take_apart_are_joined_and_named() {
    let d = tmp();
    stub_slot(&d);
    tiny_template(&d, "prompt-only", wf_literal(), "node_table", &[("prompt", ("6", "text")), ("negative", ("7", "text")), ("seed", ("3", "seed"))]);
    let f = face::face_fields(&src()).unwrap();
    let mut r = Request { mode: "raw".into(), purpose: "scratch".into(), fields: f.clone(), seed: Some(9), age: Some(27), ..Request::default() };
    r.template_ref.name = "prompt-only".into();
    let a = submit(&d, "default", r);
    assert_eq!(a.state, "queued", "{:?}", a.refusal);
    let (p, _) = paths_of(&d, &a.job_id);
    let expect: Vec<String> = POSITIVE_ORDER.iter().filter(|k| !f.get(k).is_empty()).map(|k| k.to_string()).collect();
    assert_eq!(p[0].resolved.fields_joined, expect, "none lost, in order");
    let joined = p[0].payload.pointer("/6/inputs/text").and_then(Value::as_str).unwrap();
    assert!(joined.starts_with(&f.subject) && joined.contains(&f.clothing));
}

// ───────────────────────── S1b ─────────────────────────

type Handler = Arc<dyn Fn(&str, &str, &str) -> (u16, &'static str, Vec<u8>) + Send + Sync>;

/// A one-purpose HTTP server on loopback: `(method, path?query, body) -> (status, type, bytes)`.
async fn serve(h: Handler) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { break };
            let h = h.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let (mut head_end, mut want) = (None, 0usize);
                loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if head_end.is_none() {
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            head_end = Some(i + 4);
                            let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                            want = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        }
                    }
                    if let Some(he) = head_end {
                        if buf.len() >= he + want {
                            break;
                        }
                    }
                }
                let he = head_end.unwrap_or(buf.len());
                let head = String::from_utf8_lossy(&buf[..he]).to_string();
                let mut first = head.lines().next().unwrap_or("").split_whitespace();
                let (method, path) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let body = String::from_utf8_lossy(&buf[he..]).to_string();
                let (code, ct, bytes) = h(&method, &path, &body);
                let resp = format!("HTTP/1.1 {code} X\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.write_all(&bytes).await;
                let _ = s.shutdown().await;
            });
        }
    });
    url
}

fn comfy_slot(url: &str, raisable: bool) -> Slot {
    Slot { id: "default".into(), kind: "comfyui".into(), url: url.into(), raisable, checkpoint: "sdxl-A".into(), stub_delay_ms: 0, auth: None }
}

fn stats_ok() -> Handler {
    Arc::new(|_m, p, _b| if p.starts_with("/system_stats") { (200, "application/json", br#"{"system":{"os":"posix"},"devices":[]}"#.to_vec()) } else { (404, "text/plain", b"no".to_vec()) })
}

#[tokio::test]
async fn v1_a_slot_nobody_checked_takes_nothing() {
    let d = tmp();
    let url = serve(stats_ok()).await;
    connect::save_slot(&d, &comfy_slot(&url, false)).unwrap();
    let r = submit(&d, "default", raw("a knight", 1));
    assert_eq!(code(&r), "never-validated");
    assert_eq!(r.job_id, "");
    let conn = store::open(&d).unwrap();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM job", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0, "no job was created");
}

#[tokio::test]
async fn v2_a_slot_is_ok_parked_dead_or_refused_by_what_answered() {
    let d = tmp();
    let ok = serve(stats_ok()).await;
    let s = comfy_slot(&ok, false);
    connect::save_slot(&d, &s).unwrap();
    assert_eq!(connect::validate(&d, &s).await.unwrap().state, "ok");
    assert_eq!(submit(&d, "default", raw("a knight", 1)).state, "queued");
    // Nothing listening: raisable parks, not raisable is dead.
    let gone = {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let down = comfy_slot(&gone, true);
    connect::save_slot(&d, &down).unwrap();
    assert_eq!(connect::validate(&d, &down).await.unwrap().state, "down-but-raisable");
    let parked = submit(&d, "default", raw("a knight", 2));
    assert_eq!(parked.state, "waiting_raise", "waiting, not failed");
    let dead = comfy_slot(&gone, false);
    connect::save_slot(&d, &dead).unwrap();
    assert_eq!(connect::validate(&d, &dead).await.unwrap().state, "dead");
    assert_eq!(code(&submit(&d, "default", raw("a knight", 3))), "backend-dead");
    // 401: dead, with its reason.
    let locked = serve(Arc::new(|_m, _p, _b| (401, "text/plain", b"no".to_vec()))).await;
    let s401 = comfy_slot(&locked, false);
    connect::save_slot(&d, &s401).unwrap();
    let v = connect::validate(&d, &s401).await.unwrap();
    assert_eq!((v.state.as_str(), v.reason.as_str()), ("dead", "auth-rejected"));
    // Something that answers but is not ComfyUI.
    let other = serve(Arc::new(|_m, _p, _b| (200, "application/json", br#"{"hello":1}"#.to_vec()))).await;
    let so = comfy_slot(&other, false);
    connect::save_slot(&d, &so).unwrap();
    assert_eq!(connect::validate(&d, &so).await.unwrap().reason, "not-a-comfyui-server");
    // The parked job waits its turn again once the operator raised the backend.
    let ids = release_parked(&d, "default").unwrap();
    assert_eq!(ids, vec![parked.job_id.clone()]);
    assert_eq!(job_get(&d, &parked.job_id).unwrap().state, "queued");
}

#[tokio::test]
async fn v3_a_changed_slot_has_to_be_checked_again() {
    let d = tmp();
    let ok = serve(stats_ok()).await;
    let s = comfy_slot(&ok, false);
    connect::save_slot(&d, &s).unwrap();
    connect::validate(&d, &s).await.unwrap();
    let moved = Slot { url: format!("{ok}/"), ..s.clone() };
    connect::save_slot(&d, &moved).unwrap();
    assert_eq!(code(&submit(&d, "default", raw("a knight", 1))), "validation-stale");
}

#[tokio::test]
async fn p_egress_a_backend_on_another_computer_needs_a_yes_first() {
    let d = tmp();
    let ok = serve(stats_ok()).await;
    // A non-loopback address in the config; the probe goes nowhere, so mark it ok by hand.
    let s = Slot { url: "http://render-box.lan:8188".into(), ..comfy_slot(&ok, false) };
    connect::save_slot(&d, &s).unwrap();
    let conn = store::open(&d).unwrap();
    conn.execute("INSERT INTO slot_validation (slot_id, config_hash, state, reason, at) VALUES ('default', ?1, 'ok', 'fixture', 'now')", [s.config_hash()]).unwrap();
    assert_eq!(code(&submit(&d, "default", raw("a knight", 1))), "egress-unconfirmed");
    connect::ack_egress(&d, &s).unwrap();
    assert_eq!(submit(&d, "default", raw("a knight", 1)).state, "queued");
}

/// A ComfyUI that answers `/prompt`, `/history/<id>` (with `outputs` per `nodes`) and `/view`.
fn comfy_fixture(outputs: Value, seen: Arc<Mutex<Vec<Value>>>) -> Handler {
    Arc::new(move |m, p, b| {
        if p.starts_with("/system_stats") {
            return (200, "application/json", br#"{"system":{},"devices":[]}"#.to_vec());
        }
        if m == "POST" && p.starts_with("/prompt") {
            let body: Value = serde_json::from_str(b).unwrap_or(Value::Null);
            seen.lock().unwrap().push(body["prompt"].clone());
            return (200, "application/json", br#"{"prompt_id":"p1"}"#.to_vec());
        }
        if p.starts_with("/history/p1") {
            let wf = seen.lock().unwrap().last().cloned().unwrap_or(Value::Null);
            return (200, "application/json", serde_json::to_vec(&json!({"p1": {"outputs": outputs, "prompt": [0, "p1", wf]}})).unwrap());
        }
        if p.starts_with("/view") {
            let which = if p.contains("filename=declared.png") { 1u8 } else { 2u8 };
            let h = [which; 32];
            return (200, "image/png", png::stub_portrait(&h, 16, 24));
        }
        (404, "text/plain", b"no".to_vec())
    })
}

async fn comfy_job(d: &std::path::Path, outputs: Value, req: Request) -> (Response, Arc<Mutex<Vec<Value>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let url = serve(comfy_fixture(outputs, seen.clone())).await;
    let s = comfy_slot(&url, false);
    connect::save_slot(d, &s).unwrap();
    connect::validate(d, &s).await.unwrap();
    let r = submit(d, "default", req);
    assert_eq!(r.state, "queued", "{:?}", r.refusal);
    (process(d, &r.job_id).await, seen)
}

#[tokio::test]
async fn v4_the_image_comes_from_the_declared_node_and_no_other() {
    let d = tmp();
    // The workflow's SaveImage is node 9; another node also saved something.
    let outputs = json!({"9": {"images": [{"filename": "declared.png", "subfolder": "", "type": "output"}]}, "11": {"images": [{"filename": "other.png", "subfolder": "", "type": "output"}]}});
    let (r, seen) = comfy_job(&d, outputs, raw("a knight", 5)).await;
    assert_eq!(r.state, "done", "{:?}", r.refusal);
    let (_, got) = store::get_blob(&d, &r.results[0].sha256).unwrap();
    assert_eq!(got, png::stub_portrait(&[1u8; 32], 16, 24), "the declared node's image, not the other");
    assert!(r.results[0].seed_honored, "the server's executed prompt carries the seed");
    assert!(!r.results[0].deterministic, "ComfyUI is not claimed deterministic");
    assert!(seen.lock().unwrap()[0]["7"]["inputs"]["text"].as_str().unwrap().ends_with("child, young girl, loli, teenage, schoolgirl, underage"), "the weld rode to the server");
    // The declared node made nothing.
    let d2 = tmp();
    let (r2, _) = comfy_job(&d2, json!({"11": {"images": [{"filename": "other.png", "subfolder": "", "type": "output"}]}}), raw("a knight", 5)).await;
    assert_eq!(r2.refusal.map(|x| x.code), Some("artifact-node-empty".to_string()));
    // A workflow without the declared node is refused at load.
    let d3 = tmp();
    stub_slot(&d3);
    let mut wf = wf_literal();
    wf.as_object_mut().unwrap().remove("9");
    tiny_template(&d3, "no-node", wf, "node_table", &[("prompt", ("6", "text")), ("negative", ("7", "text")), ("seed", ("3", "seed"))]);
    let mut rq = raw("a knight", 1);
    rq.template_ref.name = "no-node".into();
    assert_eq!(code(&submit(&d3, "default", rq)), "template-no-artifact-node");
}

#[tokio::test]
async fn v5_an_edited_template_is_seen_and_a_stale_pin_refuses() {
    let d = tmp();
    stub_slot(&d);
    let file = d.join("live.json");
    std::fs::write(&file, serde_json::to_vec(&templates_live_wf("v1")).unwrap()).unwrap();
    templates::register(
        &d,
        &Template {
            name: "live".into(),
            kind: "comfyui".into(),
            source: TSource::Live { path: file.to_string_lossy().into() },
            style: "placeholders".into(),
            map: BTreeMap::new(),
            artifact: Some(ArtifactDecl { node: "9".into(), output_key: "images".into() }),
            prompt_sep: ", ".into(),
            latent_multiple: 8,
        },
    )
    .unwrap();
    let mk = |id: &str, pin: Option<String>| {
        let mut r = raw("a knight", 1);
        r.request_id = id.into();
        r.template_ref = TemplateRef { name: "live".into(), pin };
        r
    };
    let a = submit(&d, "default", mk("a", None));
    let sha_a = paths_of(&d, &a.job_id).0[0].resolved.template_ref["sha"].as_str().unwrap().to_string();
    std::fs::write(&file, serde_json::to_vec(&templates_live_wf("v2")).unwrap()).unwrap();
    let b = submit(&d, "default", mk("b", None));
    let sha_b = paths_of(&d, &b.job_id).0[0].resolved.template_ref["sha"].as_str().unwrap().to_string();
    assert_ne!(sha_a, sha_b, "the edit is seen");
    assert_eq!(code(&submit(&d, "default", mk("c", Some(format!("sha256:{sha_a}"))))), "template-changed");
    assert_eq!(submit(&d, "default", mk("d", Some(format!("sha256:{sha_b}")))).state, "queued");
}

fn templates_live_wf(tag: &str) -> Value {
    let mut w = json!({"3": {"inputs": {"seed": "{{seed}}"}}, "6": {"inputs": {"text": "{{prompt}}"}}, "7": {"inputs": {"text": "{{negative}}"}}, "9": {"inputs": {"filename_prefix": "{{prefix}}"}}});
    w["8"] = json!({"inputs": {"note": tag}});
    w
}

#[tokio::test]
async fn v6_the_requests_checkpoint_is_the_only_checkpoint() {
    let d = tmp();
    stub_slot(&d);
    let mut wf = wf_literal();
    wf["4"]["inputs"]["ckpt_name"] = json!("A");
    tiny_template(&d, "ckpt", wf, "node_table", &[("prompt", ("6", "text")), ("negative", ("7", "text")), ("seed", ("3", "seed")), ("checkpoint", ("4", "ckpt_name"))]);
    let mut r = raw("a knight", 1);
    r.template_ref.name = "ckpt".into();
    r.recipe.checkpoint = "B".into();
    let a = submit(&d, "default", r.clone());
    assert_eq!(paths_of(&d, &a.job_id).0[0].payload["4"]["inputs"]["ckpt_name"], "B");
    // Neither the request nor the slot names one.
    let d2 = tmp();
    connect::save_slot(&d2, &Slot { id: "default".into(), kind: "stub".into(), url: String::new(), raisable: false, checkpoint: String::new(), stub_delay_ms: 0, auth: None }).unwrap();
    assert_eq!(code(&submit(&d2, "default", raw("a knight", 1))), "no-checkpoint");
}

#[tokio::test]
async fn v8_the_weld_is_checked_again_on_the_bytes_at_submit() {
    let d = tmp();
    stub_slot(&d);
    let a = submit(&d, "default", raw("a knight", 1));
    let conn = store::open(&d).unwrap();
    conn.execute("UPDATE job SET prepared_json = replace(prepared_json, 'young girl', 'old lady') WHERE job_id = ?1", [&a.job_id]).unwrap();
    let r = process(&d, &a.job_id).await;
    assert_eq!((r.state.as_str(), r.refusal.as_ref().map(|x| x.code.as_str())), ("refused", Some("weld-missing")));
    let b = submit(&d, "default", raw("a knight", 2));
    conn.execute("UPDATE job SET prepared_json = replace(prepared_json, 'child, young girl, loli', 'young girl, child, loli') WHERE job_id = ?1", [&b.job_id]).unwrap();
    assert_eq!(process(&d, &b.job_id).await.refusal.unwrap().code, "weld-reordered");
    assert_eq!(store::uses_of(&conn, ""), 0, "nothing was rendered");
}

#[tokio::test]
async fn p_lat_a_slow_backend_never_holds_submit() {
    let d = tmp();
    connect::save_slot(&d, &Slot { id: "default".into(), kind: "stub".into(), url: String::new(), raisable: false, checkpoint: "stub-v1".into(), stub_delay_ms: 30_000, auth: None }).unwrap();
    let t = std::time::Instant::now();
    let r = submit(&d, "default", raw("a knight", 1));
    assert_eq!(r.state, "queued");
    assert!(t.elapsed() < std::time::Duration::from_millis(500), "submit did no waiting: {:?}", t.elapsed());
    assert_eq!(job_get(&d, &r.job_id).unwrap().state, "queued");
}

#[test]
fn the_stub_picture_is_a_valid_png() {
    let b = png::stub_portrait(&[7u8; 32], 96, 144);
    assert_eq!(&b[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    assert_eq!(&b[b.len() - 8..b.len() - 4], b"IEND");
    let ihdr_w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
    assert_eq!(ihdr_w, 96);
}
