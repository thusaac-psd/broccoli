//! The names the staff search matches.

use serde::{Deserialize, Serialize};

/// Every name the caller may look up, for a client that matches them itself
/// as they type. A list is empty when the caller may not read its records.
#[derive(Debug, Default, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SearchIndex {
    pub contests: Vec<NamedRecord>,
    pub problems: Vec<NamedRecord>,
    pub contest_problems: Vec<LabelledProblem>,
    pub users: Vec<NamedUser>,
    /// The people in the contest the request names.
    pub contestants: Vec<NamedContestant>,
    /// Some list held more than the server sends and has only its newest.
    #[schema(example = false)]
    pub truncated: bool,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NamedRecord {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "Weekly Contest #42")]
    pub title: String,
}

/// A problem as one contest labels it.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct LabelledProblem {
    #[schema(example = 1)]
    pub contest_id: i32,
    #[schema(example = 3)]
    pub problem_id: i32,
    #[schema(example = "A")]
    pub label: String,
    #[schema(example = "Two Sum")]
    pub title: String,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NamedUser {
    #[schema(example = 7)]
    pub id: i32,
    #[schema(example = "team21")]
    pub username: String,
    #[schema(example = "Binary Beans")]
    pub display_name: String,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct NamedContestant {
    #[schema(example = 7)]
    pub id: i32,
    #[schema(example = "team21")]
    pub username: String,
    #[schema(example = "Binary Beans")]
    pub display_name: String,
    #[schema(example = "Lab 1")]
    pub room: Option<String>,
    #[schema(example = "A7")]
    pub seat: Option<String>,
    #[schema(example = "pc-107")]
    pub machine: Option<String>,
    #[schema(example = "Example University")]
    pub organization: Option<String>,
    #[schema(example = "EU-1")]
    pub short_name: Option<String>,
    #[schema(example = json!(["Alice", "Bob"]))]
    pub members: Vec<String>,
}
