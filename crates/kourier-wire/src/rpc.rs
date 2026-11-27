//! JSON-RPC 2.0 messages as [`serde_json::Value`]s: parsing what a client sends, building what
//! the engine answers. Batches are not used by either side and are refused.

use serde::Serialize;
use serde_json::{Value, json};

/// JSON-RPC's own error codes.
pub mod code {
    /// The body is not JSON.
    pub const PARSE_ERROR: i32 = -32700;
    /// Not a request object.
    pub const INVALID_REQUEST: i32 = -32600;
    /// No such method.
    pub const METHOD_NOT_FOUND: i32 = -32601;
    /// The parameters do not fit the method.
    pub const INVALID_PARAMS: i32 = -32602;
    /// Something broke inside the engine.
    pub const INTERNAL_ERROR: i32 = -32603;
}

/// An error answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RpcError {
    /// [`code`] or [`crate::error`].
    pub code: i32,
    /// For developers; never a message body or a name.
    pub message: String,
}

impl RpcError {
    /// An error with `code` and `message`.
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// [`code::INVALID_PARAMS`] with serde's reason (which names fields, never values).
    pub fn params(e: &serde_json::Error) -> Self {
        Self::new(code::INVALID_PARAMS, format!("invalid params: {e}"))
    }
}

/// One message a client sent.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// A request: answer it with [`response`] or [`error_response`] and its `id`.
    Request {
        /// Echoed in the answer.
        id: Value,
        /// The method name.
        method: String,
        /// `params`, `null` when absent.
        params: Value,
    },
    /// A notification: no answer.
    Notification {
        /// The method name.
        method: String,
        /// `params`, `null` when absent.
        params: Value,
    },
    /// An answer to something the engine asked (it asks nothing today): ignored.
    Response,
    /// Not a valid message: answer with this error (`id` is `null` when it could not be read).
    Invalid {
        /// The id, when one could be read.
        id: Value,
        /// What is wrong.
        error: RpcError,
    },
}

/// Reads one body.
pub fn parse(body: &[u8]) -> Incoming {
    let value: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return Incoming::Invalid {
                id: Value::Null,
                error: RpcError::new(code::PARSE_ERROR, "parse error"),
            };
        }
    };
    let Value::Object(mut obj) = value else {
        return Incoming::Invalid {
            id: Value::Null,
            error: RpcError::new(code::INVALID_REQUEST, "not a request object"),
        };
    };
    let id = obj.remove("id");
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Incoming::Invalid {
            id: id.unwrap_or(Value::Null),
            error: RpcError::new(code::INVALID_REQUEST, "jsonrpc must be \"2.0\""),
        };
    }
    let params = obj.remove("params").unwrap_or(Value::Null);
    match obj.remove("method") {
        Some(Value::String(method)) => match id {
            None => Incoming::Notification { method, params },
            Some(id @ (Value::Number(_) | Value::String(_) | Value::Null)) => {
                Incoming::Request { id, method, params }
            }
            Some(_) => Incoming::Invalid {
                id: Value::Null,
                error: RpcError::new(code::INVALID_REQUEST, "bad id"),
            },
        },
        Some(_) => Incoming::Invalid {
            id: id.unwrap_or(Value::Null),
            error: RpcError::new(code::INVALID_REQUEST, "method must be a string"),
        },
        None if obj.contains_key("result") || obj.contains_key("error") => Incoming::Response,
        None => Incoming::Invalid {
            id: id.unwrap_or(Value::Null),
            error: RpcError::new(code::INVALID_REQUEST, "no method"),
        },
    }
}

/// The body of a success answer.
pub fn response(id: &Value, result: &impl Serialize) -> Vec<u8> {
    let result = serde_json::to_value(result).unwrap_or(Value::Null);
    json!({"jsonrpc": "2.0", "id": id, "result": result})
        .to_string()
        .into_bytes()
}

/// The body of an error answer.
pub fn error_response(id: &Value, error: &RpcError) -> Vec<u8> {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": error.code, "message": error.message},
    })
    .to_string()
    .into_bytes()
}

/// The body of a notification.
pub fn notification(method: &str, params: &impl Serialize) -> Vec<u8> {
    let params = serde_json::to_value(params).unwrap_or(Value::Null);
    json!({"jsonrpc": "2.0", "method": method, "params": params})
        .to_string()
        .into_bytes()
}

/// The body of a request (the test clients' side).
pub fn request(id: u64, method: &str, params: &impl Serialize) -> Vec<u8> {
    let params = serde_json::to_value(params).unwrap_or(Value::Null);
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        .to_string()
        .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_notifications_and_answers_are_told_apart() {
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":7,"method":"hello","params":{"a":1}}"#),
            Incoming::Request {
                id: json!(7),
                method: "hello".into(),
                params: json!({"a": 1}),
            }
        );
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","method":"client.focus"}"#),
            Incoming::Notification {
                method: "client.focus".into(),
                params: Value::Null,
            }
        );
        assert_eq!(
            parse(br#"{"jsonrpc":"2.0","id":1,"result":null}"#),
            Incoming::Response
        );
    }

    #[test]
    fn invalid_messages_say_why() {
        let code_of = |b: &[u8]| match parse(b) {
            Incoming::Invalid { error, .. } => error.code,
            other => panic!("{other:?}"),
        };
        assert_eq!(code_of(b"{"), code::PARSE_ERROR);
        assert_eq!(code_of(b"[]"), code::INVALID_REQUEST);
        assert_eq!(code_of(br#"{"id":1,"method":"x"}"#), code::INVALID_REQUEST);
        assert_eq!(
            code_of(br#"{"jsonrpc":"2.0","id":{},"method":"x"}"#),
            code::INVALID_REQUEST
        );
        assert_eq!(
            code_of(br#"{"jsonrpc":"2.0","id":1,"method":3}"#),
            code::INVALID_REQUEST
        );
    }

    #[test]
    fn answers_are_json_rpc() {
        let ok: Value = serde_json::from_slice(&response(&json!("a"), &json!({"x": 1}))).unwrap();
        assert_eq!(ok, json!({"jsonrpc": "2.0", "id": "a", "result": {"x": 1}}));
        let err: Value =
            serde_json::from_slice(&error_response(&json!(2), &RpcError::new(1, "no"))).unwrap();
        assert_eq!(err["error"], json!({"code": 1, "message": "no"}));
        let n: Value = serde_json::from_slice(&notification("notify", &json!([]))).unwrap();
        assert_eq!(
            n,
            json!({"jsonrpc": "2.0", "method": "notify", "params": []})
        );
    }
}
