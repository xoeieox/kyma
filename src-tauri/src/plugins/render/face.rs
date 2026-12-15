//! Portraits' source (r2 §6.1-6.3): what the host hands the plugin about a
//! character, as pure data, and the ten-field map made from it. The plugin
//! reads nothing itself. Gated details never come in (and are dropped here
//! again if they do), and the character's stated age sets the adult anchor.

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::contract::Fields;
use super::weld;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceDetail {
    pub label: String,
    pub value: String,
    pub gated: bool,
    pub family: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FaceSource {
    pub root: String,
    pub version: String,
    pub name: String,
    pub age: Option<u32>,
    pub gender: String,
    pub species: String,
    pub details: Vec<FaceDetail>,
    pub description: String,
    pub worn: Vec<String>,
    pub posture: String,
    pub setting: Option<String>,
    /// How many gated details the host left out before handing this over.
    pub gated_dropped: usize,
}

pub const DEFAULT_EXPRESSION: &str = "calm, looking at the viewer";
pub const DEFAULT_LIGHTING: &str = "soft even lighting";
pub const DEFAULT_CAMERA: &str = "portrait, head and shoulders";
pub const DEFAULT_STYLE: &str = "detailed digital painting, character portrait";
pub const DEFAULT_ENVIRONMENT: &str = "plain neutral background";

impl FaceSource {
    /// The details that may be sent, and how many were dropped.
    pub fn clean_details(&self) -> (Vec<&FaceDetail>, usize) {
        let keep: Vec<&FaceDetail> = self.details.iter().filter(|d| !d.gated && d.family.is_none() && !d.value.trim().is_empty()).collect();
        let dropped = self.details.iter().filter(|d| (d.gated || d.family.is_some()) && !d.value.trim().is_empty()).count();
        (keep, dropped + self.gated_dropped)
    }
    pub fn noun(&self) -> &'static str {
        weld::noun_of(&self.gender)
    }
}

/// The first sentence-bounded 240 characters of the prose.
pub fn description_head(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= 240 {
        return s;
    }
    let cut: String = s.chars().take(240).collect();
    match cut.rfind(['.', '!', '?']) {
        Some(i) if i > 60 => cut[..=i].to_string(),
        _ => cut,
    }
}

fn species_head(sp: &str) -> String {
    sp.split(':').next().unwrap_or("").trim().to_string()
}

fn plain_pose(posture: &str) -> String {
    let p = posture.trim().replace('_', " ");
    if p.is_empty() {
        "standing".into()
    } else {
        p
    }
}

/// What a face request says about the subject apart from the anchor: species, build, height.
pub fn subject_tail(src: &FaceSource) -> String {
    let (details, _) = src.clean_details();
    let mut bits: Vec<String> = Vec::new();
    let sp = species_head(&src.species);
    if !sp.is_empty() {
        bits.push(sp);
    }
    for d in &details {
        let l = d.label.to_lowercase();
        if l == "build" || l == "height" {
            bits.push(format!("{} {}", d.value.trim(), l));
        }
    }
    bits.join(", ")
}

/// Everything else on the card that a picture can use, as `details`.
pub fn details_text(src: &FaceSource) -> String {
    let (details, _) = src.clean_details();
    let mut bits: Vec<String> = details
        .iter()
        .filter(|d| !matches!(d.label.to_lowercase().as_str(), "age" | "gender" | "pronouns" | "build" | "height" | "weight" | "species"))
        .map(|d| format!("{}: {}", d.label.trim(), d.value.trim()))
        .collect();
    let head = description_head(&src.description);
    if !head.is_empty() {
        bits.push(head);
    }
    bits.join("; ")
}

/// The ten-field map for mode `face` (r2 §6.2). `Err` text is a plain reason.
pub fn face_fields(src: &FaceSource) -> Result<Fields, String> {
    let age = src.age.ok_or("No age is stated for this character, so Kyma won't render them.")?;
    let tail = subject_tail(src);
    let anchor = weld::anchor_text(age, src.noun());
    Ok(Fields {
        subject: if tail.is_empty() { anchor } else { format!("{anchor}, {tail}") },
        expression: DEFAULT_EXPRESSION.into(),
        clothing: src.worn.join(", "),
        pose: plain_pose(&src.posture),
        details: details_text(src),
        environment: src.setting.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| DEFAULT_ENVIRONMENT.into()),
        lighting: DEFAULT_LIGHTING.into(),
        camera: DEFAULT_CAMERA.into(),
        style: DEFAULT_STYLE.into(),
        negative: String::new(),
    })
}

/// A hash of only the render-relevant face fields: posture, setting and time are out.
pub fn look_hash(src: &FaceSource) -> String {
    let (details, _) = src.clean_details();
    let v = json!({
        "age": src.age, "noun": src.noun(), "species": species_head(&src.species),
        "details": details.iter().map(|d| json!([d.label.trim(), d.value.trim()])).collect::<Vec<_>>(),
        "description": description_head(&src.description), "worn": src.worn,
    });
    format!("{:x}", Sha256::digest(crate::agent::canonical(&v).as_bytes()))
}
