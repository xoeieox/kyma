//! The three hook points for consent and authorization (Final VM Run slice 8; the scope file says
//! Kyma builds the hook points and the machine side builds the rest).
//!
//! `before_share`, `before_take` and `before_publish_fork` each receive the verdict the caller
//! has (or `None`: nothing was asked, and why), pass it through **unchanged**, and log what
//! passed. Nothing here decides anything. When the machine side lands the consent mechanics, the
//! body of `pass` is the one place that grows; the callers already stop on `Use::allowed`
//! (D-346: consent that can't be asked means view only), which stays Kyma's reading of a
//! verdict, not a rule about who may do what.

use serde::Serialize;

use super::ledger::Ledger;
use super::Use;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum Point {
    BeforeShare,
    BeforeTake,
    BeforePublishFork,
}

impl Point {
    pub fn name(self) -> &'static str {
        match self {
            Point::BeforeShare => "before_share",
            Point::BeforeTake => "before_take",
            Point::BeforePublishFork => "before_publish_fork",
        }
    }
}

/// What a hook is told about the action coming up.
#[derive(Debug, Clone)]
pub struct Call<'a> {
    pub point: Point,
    pub kind: &'a str,
    /// The work's Kyma hash.
    pub work: &'a str,
    pub label: &'a str,
    /// What the action would be (`view`, `fork`); `None` for sharing your own work, where nothing is asked.
    pub capability: Option<&'a str>,
    /// Why there is no verdict, when there is none.
    pub note: &'a str,
}

/// One logged pass.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Pass {
    pub id: i64,
    pub at: String,
    pub hook: String,
    pub kind: String,
    pub work: String,
    pub label: String,
    pub capability: String,
    /// The verdict as it came in (`permitted`, `denied`, `undeclared`), or empty when there was none.
    pub verdict: String,
    pub http: u16,
    pub code: String,
    pub words: String,
    /// What Kyma's reading of the verdict let the action do. `None` when there was no verdict.
    pub allowed: Option<bool>,
    pub note: String,
}

/// Pass the verdict through and log it. Returns the verdict exactly as given.
pub fn pass(lg: &Ledger, call: &Call, verdict: Option<Use>, at: &str) -> Result<Option<Use>, String> {
    lg.record_hook(call, verdict.as_ref(), at)?;
    Ok(verdict)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::seams::Verdict;

    fn u(v: Verdict) -> Use {
        Use { verdict: v, capability: "fork".into(), http: 501, code: "consent_gate_unbuilt".into(), words: "not built".into(), allowed: false, raw: "{}".into() }
    }

    #[test]
    fn a_hook_passes_the_verdict_through_unchanged_and_logs_it() {
        let lg = Ledger::memory();
        let c = Call { point: Point::BeforePublishFork, kind: "bundle", work: "sha256:a", label: "K", capability: Some("fork"), note: "" };
        let given = u(Verdict::Undeclared);
        let out = pass(&lg, &c, Some(given.clone()), "t").unwrap();
        assert_eq!(out, Some(given));
        let none = pass(&lg, &Call { point: Point::BeforeShare, capability: None, note: "your own work: nothing to ask", ..c.clone() }, None, "t").unwrap();
        assert!(none.is_none());
        let log = lg.hooks(10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!((log[1].hook.as_str(), log[1].verdict.as_str(), log[1].allowed), ("before_publish_fork", "undeclared", Some(false)));
        assert_eq!((log[0].hook.as_str(), log[0].verdict.as_str(), log[0].allowed), ("before_share", "", None));
    }
}
