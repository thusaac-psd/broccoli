use crate::error::AppError;

pub fn validate_sorting_params(
    sort_by: Option<&str>,
    sort_order: Option<&str>,
    allowed_fields: &[&str],
) -> Result<(), AppError> {
    if let Some(field) = sort_by
        && !allowed_fields.contains(&field)
    {
        return Err(AppError::Validation(format!(
            "Invalid sort field '{}'. Allowed: {}",
            field,
            allowed_fields.join(", ")
        )));
    }

    if let Some(order) = sort_order {
        let order_lower = order.to_lowercase();
        if order_lower != "asc" && order_lower != "desc" {
            return Err(AppError::Validation(
                "sort_order must be 'asc' or 'desc'".into(),
            ));
        }
    }

    Ok(())
}

/// What a list's search box matches: the title containing the text (any
/// case), or, for text that is a whole number, also the record of that id,
/// so a record is found by what people know it by, its name or its number.
/// Empty text matches everything.
pub fn title_or_id<T, I>(search: &str, title: T, id: I) -> sea_orm::Condition
where
    T: sea_orm::ColumnTrait,
    I: sea_orm::ColumnTrait,
{
    names_or_id(search, [title], id)
}

/// [`title_or_id`] for a record known by more than one name, such as a
/// user's username and display name: any of `names` containing the text, or
/// the record of that id.
pub fn names_or_id<T, I>(
    search: &str,
    names: impl IntoIterator<Item = T>,
    id: I,
) -> sea_orm::Condition
where
    T: sea_orm::ColumnTrait,
    I: sea_orm::ColumnTrait,
{
    use sea_orm::ExprTrait;
    use sea_orm::prelude::Expr;
    use sea_orm::sea_query::{Func, LikeExpr};

    let text = search.trim();
    let mut any = sea_orm::Condition::any();
    if text.is_empty() {
        return sea_orm::Condition::all();
    }
    let term = crate::models::shared::escape_like(text).to_lowercase();
    for name in names {
        any = any.add(
            Expr::expr(Func::lower(Expr::col(name)))
                .like(LikeExpr::new(format!("%{term}%")).escape('\\')),
        );
    }
    if let Ok(number) = text.trim_start_matches('#').parse::<i32>() {
        any = any.add(id.eq(number));
    }
    any
}
