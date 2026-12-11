//! A USP Service: the app's own objects, registered with the gateway's
//! USP Broker so that a Controller reads, sets and subscribes to them
//! through the gateway's agent like any other part of the data model.

mod pb;
mod service;
mod uds;

pub use service::{start, Model, Param, Schema};

/// USP ParamValueType, for a parameter's `ty`.
pub const STRING: u8 = 8;
pub const UNSIGNED_INT: u8 = 9;
