//! Core of postgrad: a personal learning vault fed by mouse-shake captures.
//!
//! The [`Postgrad`] facade is the whole public surface a UI shell needs: each
//! of its methods maps one-to-one onto a command, and [`Event`]s report what
//! changes in the background. The building blocks (shake detection, the
//! capture inbox, note parsing, spaced repetition, agent orchestration) are
//! public modules of their own.

pub mod agent;
pub mod app;
pub mod capture;
pub mod cards;
pub mod error;
pub mod events;
pub mod frontmatter;
pub mod migrate;
pub mod notes;
pub mod settings;
pub mod shake;
pub mod srs;
pub mod tutor;
pub mod vault;

pub use agent::{AgentKind, AgentRun, DetectedAgents, Permissions, RunKind, RunStatus, Status};
pub use app::{Postgrad, INGEST_BATCH_SIZE};
pub use capture::{Capture, CaptureStatus, NewCapture};
pub use error::{Error, Result};
pub use events::Event;
pub use migrate::MigrationReport;
pub use notes::{
    BrokenLink, Graph, GraphEdge, GraphNode, Note, NoteKind, NoteRef, NoteSource, SearchHit,
};
pub use settings::{AgentPreference, AppConfig, Settings};
pub use shake::{Sensitivity, ShakeConfig, ShakeDetector, ShakeEvent};
pub use srs::{Card, CardState, ReviewStats, SyncReport};
pub use tutor::{
    TutorKind, TutorMessage, TutorRole, TutorSession, TutorSkill, TutorStatus, TutorTranscript,
};
pub use vault::Vault;
