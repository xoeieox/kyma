//! Plugins (Final VM Run slice 4, D-168, D-316). A plugin lives outside the
//! engine: it reads what Kyma recorded (handed to it as plain data), keeps its
//! own files, and hands things back only as input, through `seam`. A plugin
//! never writes the ledger and never reaches `library` or `chat` (the
//! boundary test holds that). The host (`commands/`) builds what a plugin
//! reads and carries what it hands back.

pub mod render;
pub mod seams;

/// A plugin as the Content screen lists it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct PluginRow {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub about: &'static str,
}

pub const ALL: &[PluginRow] = &[
    PluginRow {
        id: "seams",
        name: "Seams",
        version: seams::VERSION,
        about: "Your identity and your link to a Seams node on this machine. It signs what you choose to deposit, keeps the node's answer word for word, and asks before using other people's work. Nothing is sent until you ask, and only to loopback.",
    },
    PluginRow {
    id: "render",
    name: "Images",
    version: render::VERSION,
    about: "Makes pictures from what Kyma records, starting with portraits. It reads the card, hands an image back only when you accept it, and never touches the story. Nothing is made until you ask.",
    },
];
