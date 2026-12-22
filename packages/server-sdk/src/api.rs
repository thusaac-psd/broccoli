use crate::error::SdkError;
use crate::types::PluginHttpResponse;

/// A route's success: 200 with `T` as its JSON body. A handler that returns
/// it says in its signature what the route answers, which is what
/// `testing::Contract` writes for the plugin's frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer<T>(pub T);

/// A route's success that made something: 201 with `T` as its JSON body.
/// Otherwise as [`Answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created<T>(pub T);

/// The success of a shared read (`[server.routes.shared]`), as [`Answer`]:
/// one body for every viewer of a class, or a request to be asked again for
/// each viewer by name ([`PluginHttpResponse::per_viewer`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedAnswer<T> {
    Everyone(T),
    PerViewer,
}

/// What a route handler may answer success with: an [`Answer`], a
/// [`Created`], a [`SharedAnswer`], or a [`PluginHttpResponse`] built by hand.
pub trait RouteAnswer {
    fn into_response(self) -> Result<PluginHttpResponse, ApiError>;
}

impl RouteAnswer for PluginHttpResponse {
    fn into_response(self) -> Result<PluginHttpResponse, ApiError> {
        Ok(self)
    }
}

fn success(status: u16, body: impl serde::Serialize) -> Result<PluginHttpResponse, ApiError> {
    Ok(PluginHttpResponse {
        status,
        body: Some(serde_json::to_value(body)?),
        per_viewer: false,
    })
}

impl<T: serde::Serialize> RouteAnswer for Answer<T> {
    fn into_response(self) -> Result<PluginHttpResponse, ApiError> {
        success(200, self.0)
    }
}

impl<T: serde::Serialize> RouteAnswer for Created<T> {
    fn into_response(self) -> Result<PluginHttpResponse, ApiError> {
        success(201, self.0)
    }
}

impl<T: serde::Serialize> RouteAnswer for SharedAnswer<T> {
    fn into_response(self) -> Result<PluginHttpResponse, ApiError> {
        match self {
            Self::Everyone(body) => success(200, body),
            Self::PerViewer => Ok(PluginHttpResponse::per_viewer()),
        }
    }
}

/// A [`RouteAnswer`] whose type says what its body holds.
pub trait TypedAnswer: RouteAnswer {
    type Body;
}

impl<T: serde::Serialize> TypedAnswer for Answer<T> {
    type Body = T;
}

impl<T: serde::Serialize> TypedAnswer for Created<T> {
    type Body = T;
}

impl<T: serde::Serialize> TypedAnswer for SharedAnswer<T> {
    type Body = T;
}

/// Why a plugin route handler did not answer with success.
///
/// It is one of two things, and only the first ever reaches the caller:
///
/// - a client error, the response the handler built with
///   [`PluginHttpResponse::refuse`] (or any other non-5xx response);
/// - an internal error: every [`SdkError`] (a failed query, a host call
///   refused, a serialization error) and anything [`ApiError::internal`]
///   wraps. Its detail goes to the server log and the caller gets the host's
///   generic 500 `INTERNAL_ERROR`, so database or host text never reaches a
///   response body.
#[derive(Debug)]
pub struct ApiError(Failure);

#[derive(Debug)]
enum Failure {
    Response(PluginHttpResponse),
    Internal(String),
}

impl ApiError {
    /// An internal error with `detail` for the server log.
    pub fn internal(detail: impl Into<String>) -> Self {
        Self(Failure::Internal(detail.into()))
    }

    /// Whether this is an internal error.
    pub fn is_internal(&self) -> bool {
        matches!(self.0, Failure::Internal(_))
    }

    /// The response the caller receives. An internal error is a bodiless
    /// 500 here; the host answers it with its generic error body.
    pub fn into_response(self) -> PluginHttpResponse {
        match self.0 {
            Failure::Response(r) => r,
            Failure::Internal(_) => PluginHttpResponse {
                status: 500,
                body: None,
                per_viewer: false,
            },
        }
    }

    /// The client error's response, or the internal error's detail.
    pub fn into_result(self) -> Result<PluginHttpResponse, String> {
        match self.0 {
            Failure::Response(r) => Ok(r),
            Failure::Internal(detail) => Err(detail),
        }
    }
}

impl From<SdkError> for ApiError {
    fn from(e: SdkError) -> Self {
        Self::internal(e.to_string())
    }
}

impl From<PluginHttpResponse> for ApiError {
    fn from(r: PluginHttpResponse) -> Self {
        Self(Failure::Response(r))
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        Self::internal(e.to_string())
    }
}

/// A plugin bug the SDK reports as text, such as reading the contest of a
/// route that declares none.
impl From<String> for ApiError {
    fn from(detail: String) -> Self {
        Self::internal(detail)
    }
}

/// The request's body as `T`, for a handler that takes one parsed. A missing
/// or malformed body is refused with 400 and the plugin's own `code`.
pub fn parse_body<T: serde::de::DeserializeOwned>(
    req: &crate::types::PluginHttpRequest,
    code: impl crate::types::RefusalCode,
) -> Result<T, ApiError> {
    let parsed = match &req.body {
        Some(body) => T::deserialize(body).map_err(|e| format!("Invalid request body: {e}")),
        None => Err("Missing request body".to_owned()),
    };
    parsed.map_err(|message| PluginHttpResponse::refuse(400, code, message).into())
}

/// Run a route handler on the proxy's JSON request. A client error is
/// returned as the response; an internal error fails the call, which the
/// host logs and answers with 500 `INTERNAL_ERROR`.
#[cfg(target_arch = "wasm32")]
pub fn run_api_handler<A: RouteAnswer>(
    input: &str,
    handler: impl FnOnce(&crate::sdk::Host, &crate::types::PluginHttpRequest) -> Result<A, ApiError>,
) -> extism_pdk::FnResult<String> {
    let host = crate::sdk::Host::new();
    let req: crate::types::PluginHttpRequest =
        serde_json::from_str(input).map_err(|e| SdkError::Serialization(e.to_string()))?;
    let answer = handler(&host, &req).and_then(RouteAnswer::into_response);
    let resp = match answer.map_err(ApiError::into_result) {
        Ok(r) | Err(Ok(r)) => r,
        Err(Err(detail)) => return Err(extism_pdk::Error::msg(detail).into()),
    };
    Ok(serde_json::to_string(&resp)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sdk_errors_never_reach_the_response_body() {
        let err = ApiError::from(SdkError::Database(
            "permission denied for table submission".into(),
        ));
        assert!(err.is_internal());
        let resp = err.into_response();
        assert_eq!(resp.status, 500);
        assert!(resp.body.is_none());
    }

    #[test]
    fn an_answer_is_its_value_with_200() {
        let resp = Answer(vec![1, 2]).into_response().unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, Some(serde_json::json!([1, 2])));
        assert_eq!(Created(1).into_response().unwrap().status, 201);
    }

    #[test]
    fn a_shared_answer_is_its_value_or_the_ask_for_a_viewer() {
        let everyone = SharedAnswer::Everyone(1).into_response().unwrap();
        assert_eq!((everyone.status, everyone.per_viewer), (200, false));
        assert_eq!(everyone.body, Some(serde_json::json!(1)));
        let named = SharedAnswer::<i32>::PerViewer.into_response().unwrap();
        assert!(named.per_viewer);
        assert_eq!(named.body, None);
    }

    #[test]
    fn a_missing_or_malformed_body_is_refused_with_the_plugins_code() {
        crate::refusal_codes! {
            enum Refusal {
                BadBody = "BAD_BODY",
            }
        }
        let mut req = crate::types::PluginHttpRequest {
            method: "POST".into(),
            path: String::new(),
            params: Default::default(),
            query: Default::default(),
            headers: Default::default(),
            body: None,
            auth: None,
            contest: None,
            problem_id: None,
            viewer: None,
        };
        let refusal = |req: &_| {
            let resp = parse_body::<Vec<i32>>(req, Refusal::BadBody)
                .unwrap_err()
                .into_response();
            (resp.status, resp.body.unwrap()["code"].clone())
        };
        assert_eq!(refusal(&req), (400, "BAD_BODY".into()));
        req.body = Some(serde_json::json!({ "not": "a list" }));
        assert_eq!(refusal(&req), (400, "BAD_BODY".into()));
        req.body = Some(serde_json::json!([1, 2]));
        assert_eq!(
            parse_body::<Vec<i32>>(&req, Refusal::BadBody).unwrap(),
            [1, 2]
        );
    }

    #[test]
    fn client_errors_carry_the_host_error_shape() {
        crate::refusal_codes! {
            enum Refusal {
                MatchNotFound = "MATCH_NOT_FOUND",
            }
        }
        let resp = ApiError::from(PluginHttpResponse::refuse(
            404,
            Refusal::MatchNotFound,
            "Match not found",
        ))
        .into_response();
        assert_eq!(resp.status, 404);
        assert_eq!(
            resp.body,
            Some(serde_json::json!({"code": "MATCH_NOT_FOUND", "message": "Match not found"}))
        );
    }
}
