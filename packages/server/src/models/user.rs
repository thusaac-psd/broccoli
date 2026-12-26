use broccoli_api_types::shared::Pagination;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// A page of the user list, found by name or id and narrowed to a role.
#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UserListQuery {
    #[param(example = 1)]
    pub page: Option<u64>,
    #[param(example = 20)]
    pub per_page: Option<u64>,
    /// Matches a username or display name containing the text, or the user
    /// of that id.
    #[param(example = "alice")]
    pub search: Option<String>,
    /// Only users who hold this role.
    #[param(example = "contestant")]
    pub role: Option<String>,
    /// `created_at` (the default), `id`, `username` or `display_name`.
    #[param(example = "username")]
    pub sort_by: Option<String>,
    #[param(example = "asc")]
    pub sort_order: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct UserListResponse {
    pub data: Vec<UserResponse>,
    pub pagination: Pagination,
}

/// The first users whose username or display name contains `search`, or of
/// that id: the names a filter offers to pick from.
#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UserLookupQuery {
    #[param(example = "ali")]
    pub search: Option<String>,
    /// Only users not taking part in this contest.
    #[param(example = 3)]
    pub not_in_contest: Option<i32>,
    /// Only users with these usernames, comma-separated and matched in any
    /// case: at most 100, as an answer holds.
    #[param(example = "alice,bob")]
    pub usernames: Option<String>,
    /// How many to answer: 20 by default, at most 100.
    #[param(example = 20)]
    pub per_page: Option<u64>,
}

/// A user as a picker names them.
#[derive(Serialize, utoipa::ToSchema)]
pub struct UserLookupItem {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "alice")]
    pub username: String,
    pub display_name: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct UserResponse {
    #[schema(example = 1)]
    pub id: i32,
    #[schema(example = "alice")]
    pub username: String,
    pub display_name: String,
    #[schema(example = json!(["contestant"]))]
    pub roles: Vec<String>,
    /// Whether the account has a password. One without (imported without its
    /// secrets) cannot sign in until an admin sets one.
    pub has_password: bool,
    #[schema(example = "2026-03-05T10:00:00Z")]
    pub created_at: DateTime<Utc>,
}

impl From<crate::entity::user::ModelEx> for UserResponse {
    fn from(user: crate::entity::user::ModelEx) -> Self {
        Self {
            id: user.id,
            username: user.username,
            display_name: user.display_name,
            roles: user.roles.into_iter().map(|r| r.name).collect(),
            has_password: user.password.is_some(),
            created_at: user.created_at,
        }
    }
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct UpdateUserRequest {
    pub username: Option<String>,
    /// Omit to keep the current name. Updates require user:manage.
    pub display_name: Option<String>,
    pub password: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RoleAssignmentRequest {
    #[schema(example = "admin")]
    pub role: String,
}

/// Users a bulk action acts on.
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkUsersRequest {
    #[schema(example = json!([4, 8]))]
    pub user_ids: Vec<i32>,
}

/// Whether a bulk role change gives the role or takes it.
#[derive(Clone, Copy, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum RoleChange {
    Add,
    Remove,
}

/// One role given to, or taken from, several users.
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkRoleChangeRequest {
    #[schema(example = json!([4, 8]))]
    pub user_ids: Vec<i32>,
    #[schema(example = "problem_setter")]
    pub role: String,
    pub action: RoleChange,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct PermissionGrantRequest {
    #[schema(example = "manage_users")]
    pub permission: String,
}

/// Omit password to generate a random password. Accounts receive the default roles.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct CreateUserRequest {
    pub username: String,
    /// Defaults to the initial username when omitted or blank.
    pub display_name: Option<String>,
    pub password: Option<String>,
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct BulkCreateUsersRequest {
    pub users: Vec<CreateUserRequest>,
}

/// Credentials are returned only in the creation response, never in user listings.
#[derive(Serialize, utoipa::ToSchema)]
pub struct CreatedUserResponse {
    pub id: i32,
    pub username: String,
    pub display_name: String,
    pub roles: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub password: String,
}

/// The longest display name an account may have, in characters.
pub const DISPLAY_NAME_MAX_CHARS: usize = 64;

/// Display-name rules shared by every write. Any script is allowed. U+FFFD is
/// refused: it is what a client puts in place of letters it decoded with the
/// wrong encoding (a GBK or Windows-1252 roster read as UTF-8), so a name
/// holding it is already garbled and would be shown and printed that way.
pub fn normalize_display_name(name: &str) -> Result<String, crate::error::AppError> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > DISPLAY_NAME_MAX_CHARS
        || name
            .chars()
            .any(|c| c.is_control() || c == char::REPLACEMENT_CHARACTER)
    {
        return Err(crate::error::AppError::Validation(format!(
            "Display name must be 1-{DISPLAY_NAME_MAX_CHARS} characters without control characters or U+FFFD"
        )));
    }
    Ok(name.to_owned())
}

pub fn validate_account_credentials(
    username: &str,
    password: Option<&str>,
) -> Result<(), crate::error::AppError> {
    normalize_username(username)?;
    if let Some(password) = password {
        validate_password(password)?;
    }
    Ok(())
}

/// The longest username an account may have.
pub const USERNAME_MAX_CHARS: usize = 32;

/// Username rules shared by registration, account creation and user update.
/// Returns the trimmed name, which is what callers store: login trims its
/// input, so a stored `" bob"` could never log in.
pub fn normalize_username(username: &str) -> Result<String, crate::error::AppError> {
    use crate::error::AppError;
    let username = username.trim();
    if username.is_empty() || username.chars().count() > USERNAME_MAX_CHARS {
        return Err(AppError::Validation(format!(
            "Username must be 1-{USERNAME_MAX_CHARS} characters"
        )));
    }
    if !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(AppError::Validation(
            "Username must contain only letters, digits, and underscores".into(),
        ));
    }
    Ok(username.to_owned())
}

/// The shortest and longest password an account may have, in bytes.
pub const PASSWORD_BYTES: std::ops::RangeInclusive<usize> = 8..=128;

/// Password rules shared by registration, account creation and user update.
pub fn validate_password(password: &str) -> Result<(), crate::error::AppError> {
    if !PASSWORD_BYTES.contains(&password.len()) {
        return Err(crate::error::AppError::Validation(format!(
            "Password must be {}-{} bytes",
            PASSWORD_BYTES.start(),
            PASSWORD_BYTES.end()
        )));
    }
    Ok(())
}

/// The most accounts one bulk import creates. One request hashes every
/// password it creates before answering, on at most half the password pool,
/// so the cap bounds how long it holds the request (about a thousand Argon2
/// hashes, seconds on a few cores, well inside the request timeout), the
/// body it sends (well under the default JSON limit) and its transaction.
/// A larger roster goes in several imports, which the admin app sends one
/// after another.
pub const BULK_CREATE_USERS_MAX: usize = 1000;

pub fn validate_create_users(users: &[CreateUserRequest]) -> Result<(), crate::error::AppError> {
    use crate::error::AppError;
    if users.is_empty() || users.len() > BULK_CREATE_USERS_MAX {
        return Err(AppError::Validation(format!(
            "Provide between 1 and {BULK_CREATE_USERS_MAX} users per import"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    for entry in users {
        validate_account_credentials(&entry.username, entry.password.as_deref())?;
        if !seen.insert(crate::entity::user::username_key(&entry.username)) {
            return Err(AppError::Validation(format!(
                "Duplicate username: '{}'",
                entry.username.trim()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::normalize_display_name;

    #[test]
    fn display_names_trim_whitespace_and_count_unicode_characters() {
        assert_eq!(normalize_display_name(" 第一队 🌱 ").unwrap(), "第一队 🌱");
        assert!(normalize_display_name(&"🌱".repeat(64)).is_ok());
        assert_eq!(normalize_display_name("ØUUU").unwrap(), "ØUUU");
        assert_eq!(normalize_display_name("∅UUU").unwrap(), "∅UUU");
        for name in [
            " ".to_owned(),
            "🌱".repeat(65),
            "bad\nname".to_owned(),
            "\u{FFFD}UUU".to_owned(),
        ] {
            assert!(normalize_display_name(&name).is_err());
        }
    }
}
