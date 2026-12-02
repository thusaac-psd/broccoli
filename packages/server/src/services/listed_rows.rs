//! Paging a listed plugin route's answer ([`RouteList`]): the handler
//! computes the whole list, and the host serves each caller one page of it,
//! the rows matching their search, and the row they pin.

use std::collections::HashMap;

use plugin_core::manifest::RouteList;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::error::AppError;
use crate::models::shared::PageWindow;

/// Rows per page when a caller names none.
pub const DEFAULT_PER_PAGE: u64 = 50;
/// The most rows a page holds.
pub const MAX_PER_PAGE: u64 = 200;

/// A listed route's whole answer, kept to serve pages of, with the version
/// that names its content: two answers share a version exactly when they
/// hold the same JSON, so a caller reading every page can tell whether the
/// list changed between them.
#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    body: Value,
    version: String,
    /// The answer's size as JSON text.
    size: usize,
}

impl Listed {
    pub fn new(body: Value) -> Result<Self, serde_json::Error> {
        let text = serde_json::to_vec(&body)?;
        let digest = Sha256::digest(&text);
        Ok(Self {
            body,
            version: hex::encode(&digest[..8]),
            size: text.len(),
        })
    }

    pub fn size(&self) -> usize {
        self.size
    }
}

/// What one caller asks of a listed route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRequest {
    window: PageWindow,
    search: Option<String>,
    pin: Option<String>,
}

impl ListRequest {
    /// The caller's request, taken off `query` so the handler never reads
    /// it: a `page` or `per_page` that is not a number is refused.
    pub fn take(query: &mut HashMap<String, String>) -> Result<Self, AppError> {
        let mut number = |name: &str| {
            query
                .remove(name)
                .map(|value| {
                    value
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| AppError::Validation(format!("{name} must be a number")))
                })
                .transpose()
        };
        let page = number("page")?;
        let per_page = number("per_page")?;
        let window = PageWindow::with_bounds(page, per_page, DEFAULT_PER_PAGE, MAX_PER_PAGE)?;
        let text = |value: Option<String>| {
            value
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        Ok(Self {
            window,
            search: text(query.remove("search")).map(|search| search.to_lowercase()),
            pin: text(query.remove("pin")),
        })
    }

    /// The page of `body`'s rows this request asks for, in the shape
    /// [`RouteList`] describes, or why `body` holds no list.
    pub fn page(&self, list: &RouteList, listed: &Listed) -> Result<Value, String> {
        let Some(object) = listed.body.as_object() else {
            return Err("the answer is not an object".into());
        };
        let Some(rows) = object.get(&list.field).and_then(Value::as_array) else {
            return Err(format!("the answer's `{}` is not an array", list.field));
        };
        let offset = usize::try_from(self.window.offset()).unwrap_or(usize::MAX);
        let limit = usize::try_from(self.window.limit()).unwrap_or(usize::MAX);
        let mut total = 0usize;
        let mut page = Vec::new();
        for row in rows.iter().filter(|row| self.matches(list, row)) {
            if total >= offset && page.len() < limit {
                page.push(row.clone());
            }
            total += 1;
        }
        let pinned = self.pin.as_deref().and_then(|pin| {
            rows.iter()
                .find(|row| row.get(&list.key).and_then(text).as_deref() == Some(pin))
        });
        // Every field but the rows, which only this page's are copied of.
        let mut answer: Map<String, Value> = object
            .iter()
            .filter(|(name, _)| **name != list.field)
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        answer.insert(list.field.clone(), Value::Array(page));
        answer.insert(
            "pagination".into(),
            serde_json::to_value(self.window.pagination(total as u64))
                .map_err(|e| e.to_string())?,
        );
        answer.insert("pinned".into(), pinned.cloned().unwrap_or(Value::Null));
        answer.insert("list_version".into(), Value::String(listed.version.clone()));
        Ok(Value::Object(answer))
    }

    fn matches(&self, list: &RouteList, row: &Value) -> bool {
        let Some(search) = &self.search else {
            return true;
        };
        list.search.iter().any(|field| {
            row.get(field)
                .and_then(text)
                .is_some_and(|value| value.to_lowercase().contains(search.as_str()))
        })
    }
}

/// A row field as text: a string as it is, a number in decimal.
fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list() -> RouteList {
        RouteList {
            field: "rows".into(),
            key: "user_id".into(),
            search: vec!["username".into(), "display_name".into()],
        }
    }

    fn board() -> Value {
        let names = [
            "Ada", "Grace", "Alan", "Edsger", "Barbara", "Donald", "Frances",
        ];
        json!({
            "title": "Board",
            "rows": names.iter().enumerate().map(|(i, name)| json!({
                "user_id": i + 1,
                "username": format!("user{}", i + 1),
                "display_name": name,
            })).collect::<Vec<_>>(),
        })
    }

    fn listed(body: Value) -> Listed {
        Listed::new(body).unwrap()
    }

    #[test]
    fn every_page_names_the_version_of_the_list_it_was_cut_from() {
        let all = request(&[]).unwrap();
        let second = request(&[("page", "2"), ("per_page", "3")]).unwrap();
        let board_now = listed(board());
        let a = all.page(&list(), &board_now).unwrap();
        let b = second.page(&list(), &board_now).unwrap();
        assert_eq!(a["list_version"], b["list_version"]);
        assert_eq!(
            a["list_version"],
            all.page(&list(), &listed(board())).unwrap()["list_version"],
            "the same list has the same version"
        );
        let mut moved = board();
        moved["rows"].as_array_mut().unwrap().swap(0, 1);
        assert_ne!(
            a["list_version"],
            all.page(&list(), &listed(moved)).unwrap()["list_version"],
            "a reordered list has another"
        );
    }

    fn request(query: &[(&str, &str)]) -> Result<ListRequest, AppError> {
        let mut query: HashMap<String, String> = query
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        query.insert("other".into(), "kept".into());
        let request = ListRequest::take(&mut query)?;
        assert_eq!(query.len(), 1, "only the paging parameters are taken");
        Ok(request)
    }

    fn ids(answer: &Value) -> Vec<i64> {
        answer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["user_id"].as_i64().unwrap())
            .collect()
    }

    #[test]
    fn a_page_holds_its_rows_in_order_with_the_rest_of_the_answer() {
        let answer = request(&[("page", "3"), ("per_page", "3")])
            .unwrap()
            .page(&list(), &listed(board()))
            .unwrap();
        assert_eq!(ids(&answer), [7]);
        assert_eq!(answer["title"], "Board");
        assert_eq!(
            answer["pagination"],
            json!({ "page": 3, "per_page": 3, "total": 7, "total_pages": 3 })
        );
        assert_eq!(answer["pinned"], Value::Null);
        let first = request(&[])
            .unwrap()
            .page(&list(), &listed(board()))
            .unwrap();
        assert_eq!(ids(&first), [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(first["pagination"]["per_page"], DEFAULT_PER_PAGE);
        let capped = request(&[("per_page", "100000")]).unwrap();
        let capped = capped.page(&list(), &listed(board())).unwrap();
        assert_eq!(capped["pagination"]["per_page"], MAX_PER_PAGE);
        let past = request(&[("page", "9"), ("per_page", "3")]).unwrap();
        assert_eq!(
            ids(&past.page(&list(), &listed(board())).unwrap()),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn a_search_keeps_the_rows_whose_fields_contain_it_ignoring_case() {
        let answer = request(&[("search", "  aL ")])
            .unwrap()
            .page(&list(), &listed(board()))
            .unwrap();
        assert_eq!(ids(&answer), [3, 6], "Alan and Donald");
        assert_eq!(answer["pagination"]["total"], 2);
        let by_username = request(&[("search", "USER5")]).unwrap();
        assert_eq!(
            ids(&by_username.page(&list(), &listed(board())).unwrap()),
            [5]
        );
        let blank = request(&[("search", "   ")]).unwrap();
        assert_eq!(
            blank.page(&list(), &listed(board())).unwrap()["pagination"]["total"],
            7
        );
    }

    #[test]
    fn a_pinned_row_comes_apart_from_the_page_and_the_search() {
        let answer = request(&[("per_page", "2"), ("search", "grace"), ("pin", "6")])
            .unwrap()
            .page(&list(), &listed(board()))
            .unwrap();
        assert_eq!(ids(&answer), [2]);
        assert_eq!(answer["pinned"]["display_name"], "Donald");
        let unknown = request(&[("pin", "99")]).unwrap();
        assert_eq!(
            unknown.page(&list(), &listed(board())).unwrap()["pinned"],
            Value::Null
        );
        let by_name = RouteList {
            key: "username".into(),
            ..list()
        };
        let named = request(&[("pin", "user4")]).unwrap();
        assert_eq!(
            named.page(&by_name, &listed(board())).unwrap()["pinned"]["user_id"],
            4
        );
    }

    #[test]
    fn a_page_that_is_not_a_number_is_refused() {
        for bad in [("page", "two"), ("per_page", "-1"), ("page", "")] {
            assert!(
                matches!(request(&[bad]), Err(AppError::Validation(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn an_answer_without_its_rows_is_not_a_list() {
        let request = request(&[]).unwrap();
        assert!(request.page(&list(), &listed(json!([1, 2]))).is_err());
        assert!(
            request
                .page(&list(), &listed(json!({ "rows": 3 })))
                .is_err()
        );
        assert!(
            request
                .page(&list(), &listed(json!({ "other": [] })))
                .is_err()
        );
    }
}
