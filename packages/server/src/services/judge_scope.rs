//! Which of a contest's questions a judge answers.
//!
//! A judge (`contest:manage`) assigned to problems of a contest
//! (`contest_problem_judge`) answers the questions about those problems and
//! the questions about the contest in general, and nothing else there: their
//! desk lists only those, and every write on another question is refused. A
//! judge assigned to no problem of the contest answers every question, as
//! head judges and administrators do. Announcements and direct messages are
//! the staff's whole, whatever problem they name, so a scoped judge still
//! reads them.

use std::collections::BTreeSet;

use broccoli_server_sdk::permissions as perm;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect,
};

use crate::entity::{clarification, contest_problem_judge};
use crate::error::AppError;
use crate::extractors::auth::AuthUser;

/// The questions of one contest a caller answers as staff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JudgeScope {
    /// Not staff: answers only in threads they are party to.
    NotStaff,
    /// Every question of the contest.
    All,
    /// The questions about these problems and the general ones.
    Problems(BTreeSet<i32>),
}

impl JudgeScope {
    /// The scope of `auth_user` in contest `contest_id`: one indexed read,
    /// and none for a caller who is not staff.
    pub async fn of<C: ConnectionTrait>(
        db: &C,
        auth_user: &AuthUser,
        contest_id: i32,
    ) -> Result<Self, AppError> {
        if !auth_user.has_permission(perm::CONTEST_MANAGE) {
            return Ok(Self::NotStaff);
        }
        let problems = assigned_problems(db, contest_id, auth_user.user_id).await?;
        Ok(if problems.is_empty() {
            Self::All
        } else {
            Self::Problems(problems)
        })
    }

    /// Whether the caller answers, as staff, a question about `problem_id`
    /// (`None`: about the contest in general).
    pub fn covers(&self, problem_id: Option<i32>) -> bool {
        match self {
            Self::NotStaff => false,
            Self::All => true,
            Self::Problems(problems) => problem_id.is_none_or(|p| problems.contains(&p)),
        }
    }

    /// Whether the caller acts as staff on `row`: every thread for an
    /// unscoped judge, and for a scoped one every thread but a question
    /// about a problem they are not assigned.
    pub fn covers_thread(&self, row: &clarification::Model) -> bool {
        self.covers_kind(&row.clarification_type, row.problem_id)
    }

    fn covers_kind(&self, clarification_type: &str, problem_id: Option<i32>) -> bool {
        match self {
            Self::NotStaff => false,
            _ => clarification_type != "question" || self.covers(problem_id),
        }
    }

    /// The clarifications of a contest the caller's desk lists: `None` for
    /// every one.
    pub fn listed(&self) -> Option<Condition> {
        match self {
            Self::NotStaff | Self::All => None,
            Self::Problems(problems) => Some(
                Condition::any()
                    .add(clarification::Column::ClarificationType.ne("question"))
                    .add(clarification::Column::ProblemId.is_null())
                    .add(clarification::Column::ProblemId.is_in(problems.iter().copied())),
            ),
        }
    }

    /// Whether the caller may change who answers which problem in the
    /// contest: an unscoped judge only, so a scoped one cannot widen their
    /// own scope. A system administrator may whatever their scope, so an
    /// assignment never leaves a contest with nobody to change it.
    pub fn assigns(&self) -> bool {
        matches!(self, Self::All)
    }
}

/// The problems of contest `contest_id` judge `user_id` is assigned.
pub async fn assigned_problems<C: ConnectionTrait>(
    db: &C,
    contest_id: i32,
    user_id: i32,
) -> Result<BTreeSet<i32>, DbErr> {
    Ok(contest_problem_judge::Entity::find()
        .select_only()
        .column(contest_problem_judge::Column::ProblemId)
        .filter(contest_problem_judge::Column::ContestId.eq(contest_id))
        .filter(contest_problem_judge::Column::UserId.eq(user_id))
        .into_tuple::<i32>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scoped_judge_answers_their_problems_and_general_questions_only() {
        let scope = JudgeScope::Problems([2, 3].into());
        assert!(scope.covers(None));
        assert!(scope.covers(Some(2)));
        assert!(!scope.covers(Some(4)));
        assert!(scope.covers_kind("question", Some(3)));
        assert!(!scope.covers_kind("question", Some(4)));
        assert!(scope.covers_kind("announcement", Some(4)));
        assert!(!scope.assigns());
    }

    #[test]
    fn an_unscoped_judge_answers_everything_and_assigns() {
        assert!(JudgeScope::All.covers(Some(9)));
        assert!(JudgeScope::All.listed().is_none());
        assert!(JudgeScope::All.assigns());
        assert!(!JudgeScope::NotStaff.covers(None));
        assert!(!JudgeScope::NotStaff.assigns());
    }
}
