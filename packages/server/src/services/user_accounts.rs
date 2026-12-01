use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, Set, SqlErr,
};

use crate::entity::{role, user, user_role};
use crate::error::AppError;
use crate::models::user::{CreateUserRequest, normalize_display_name};

pub struct PreparedAccount {
    pub username: String,
    pub display_name: String,
    pub password: String,
    password_hash: String,
}

/// Hash on the password pool, several at once, before opening a database
/// transaction.
pub async fn prepare_accounts(
    entries: Vec<CreateUserRequest>,
) -> Result<Vec<PreparedAccount>, AppError> {
    if entries.is_empty() {
        return Ok(Vec::new());
    }
    // Validate the entire batch before hashing passwords or writing accounts.
    let entries = entries
        .into_iter()
        .map(|entry| {
            let name = entry
                .display_name
                .as_deref()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&entry.username);
            let display_name = normalize_display_name(name)?;
            Ok((
                entry.username.trim().to_owned(),
                display_name,
                entry.password,
            ))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let entries: Vec<_> = entries
        .into_iter()
        .map(|(username, display_name, password)| {
            let password =
                password.unwrap_or_else(|| crate::utils::password::generate_password(16));
            (username, display_name, password)
        })
        .collect();
    let hashes = crate::utils::hash::hash_passwords_off_thread(
        entries
            .iter()
            .map(|(_, _, password)| password.clone())
            .collect(),
    )
    .await
    .map_err(|e| AppError::Internal(format!("Password hash error: {e}")))?;
    Ok(entries
        .into_iter()
        .zip(hashes)
        .map(
            |((username, display_name, password), password_hash)| PreparedAccount {
                username,
                display_name,
                password,
                password_hash,
            },
        )
        .collect())
}

/// Map a write of `username` to the `user` table onto the API error contract.
/// The only unique constraint besides the primary key is the active-username
/// index, so a unique violation means the username is taken (for example, a
/// race with a concurrent create or rename).
pub fn username_conflict(username: &str) -> impl FnOnce(DbErr) -> AppError + '_ {
    move |e| match e.sql_err() {
        Some(SqlErr::UniqueConstraintViolation(_)) => {
            AppError::UsernameTaken(vec![username.to_owned()])
        }
        _ => AppError::from(e),
    }
}

/// Insert an account and its default roles in the caller's transaction.
pub async fn insert_account<C: ConnectionTrait>(
    db: &C,
    account: &PreparedAccount,
) -> Result<user::Model, AppError> {
    let mut inserted = insert_accounts(db, std::slice::from_ref(account)).await?;
    inserted
        .pop()
        .ok_or_else(|| AppError::Internal("Missing inserted account".into()))
}

/// Insert `accounts` and their default roles in the caller's transaction,
/// returning the rows in the same order. The default roles are read once
/// and every role row goes in one statement, so a bulk import makes one
/// round trip per account plus a fixed few.
pub async fn insert_accounts<C: ConnectionTrait>(
    db: &C,
    accounts: &[PreparedAccount],
) -> Result<Vec<user::Model>, AppError> {
    if accounts.is_empty() {
        return Ok(Vec::new());
    }
    let roles = role::Entity::find()
        .filter(role::Column::Name.is_in(role::DEFAULT_ROLES))
        .all(db)
        .await?;
    for role_name in role::DEFAULT_ROLES {
        if !roles.iter().any(|role| role.name == role_name) {
            return Err(AppError::Internal(format!(
                "Default role '{role_name}' not found"
            )));
        }
    }
    let mut inserted = Vec::with_capacity(accounts.len());
    for account in accounts {
        let row = user::ActiveModel {
            username: Set(account.username.clone()),
            display_name: Set(account.display_name.clone()),
            password: Set(Some(account.password_hash.clone())),
            ..Default::default()
        }
        .insert(db)
        .await
        .map_err(username_conflict(&account.username))?;
        inserted.push(row);
    }
    user_role::Entity::insert_many(inserted.iter().flat_map(|user| {
        role::DEFAULT_ROLES
            .iter()
            .map(|role_name| user_role::ActiveModel {
                user_id: Set(user.id),
                role: Set((*role_name).to_owned()),
            })
    }))
    .exec(db)
    .await?;
    Ok(inserted)
}
