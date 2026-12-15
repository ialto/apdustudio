// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Ialto

//! JavaScript scripts (`.js`), run by QuickJS: see docs/js-scripts.md for the design and
//! docs/js-api.md for the API.

pub mod decoders;
pub mod engine;
pub mod fs;
pub mod host;
mod native;
pub mod readers;
pub mod session;
pub mod tree;

#[cfg(test)]
mod tests;
