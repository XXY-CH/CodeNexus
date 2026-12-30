//! Shared API error envelope re-exported from `codenexus-core` so gateway
//! handlers and embedded domain routers share the same `ErrorCode` type.

pub(super) use codenexus_core::runtime::service::{format_response, formatted, ErrorCode};
