//! The keys and settings of the judging plugins Broccoli ships that a plan
//! names. The host checks every one against the plugins it serves: a
//! problem type or checker format no plugin provides keeps the package from
//! importing, and settings no plugin takes are left out, each with a note.

/// The problem type that runs a solution on each test and checks its output.
pub const BATCH: &str = "batch";
/// The problem type that runs solutions against a CMS manager.
pub const COMMUNICATION: &str = "communication";
/// The problem type that runs a solution against a testlib interactor. The
/// communication evaluator judges it too, with the same settings.
pub const INTERACTIVE: &str = "interactive";

/// The communication evaluator's settings of a problem.
pub const COMMUNICATION_PLUGIN: &str = "communication-evaluator";
pub const COMMUNICATION_NAMESPACE: &str = "communication";

/// The IOI plugin's subtasks of a problem.
pub const SUBTASKS_PLUGIN: &str = "ioi";
pub const SUBTASKS_NAMESPACE: &str = "task";

/// The standard checkers' float tolerances of a problem.
pub const CHECKER_PLUGIN: &str = "standard-checkers";
pub const CHECKER_NAMESPACE: &str = "checker";

/// The languages plugin's file each language's submissions start in.
pub const LANGUAGES_PLUGIN: &str = "standard-languages";
pub const ENTRY_POINTS_NAMESPACE: &str = "entry-points";

/// Checker formats.
pub const TESTLIB: &str = "testlib";
pub const TOKENS: &str = "tokens";
pub const TOKENS_CASE_INSENSITIVE: &str = "tokens-case-insensitive";
pub const TOKENS_FLOAT: &str = "tokens-float";

/// IOI subtask scoring methods.
pub const ALL_OR_NOTHING: &str = "all_or_nothing";
pub const GROUP_MIN: &str = "group_min";
pub const GROUP_MUL: &str = "group_mul";
pub const SUM: &str = "sum";
