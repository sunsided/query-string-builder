//! # A query string builder for percent encoding key-value pairs
//!
//! This is a tiny helper crate for simplifying the construction of URL query strings.
//! The initial `?` question mark is automatically prepended.
//!
//! Two builders are provided:
//!
//! - [`QueryString`] borrows its keys and values and never allocates strings —
//!   neither while building nor while rendering. Use it when you assemble and
//!   format the query string in one place.
//! - [`QueryStringOwned`] owns its data and has no lifetime parameter. Use it
//!   when you want to store the builder in a struct or return it from a
//!   function. It encodes eagerly into a single buffer, so building
//!   allocates nothing beyond that buffer. A borrowing builder can be
//!   converted via [`QueryString::into_owned`].
//!
//! ## Example
//!
//! ```
//! use query_string_builder::QueryString;
//!
//! let tasty = true;
//! let qs = QueryString::new()
//!     .with("q", "🍎 apple")
//!     .with("tasty", &tasty)
//!     .with_opt("color", None::<&str>)
//!     .with_opt("category", Some("fruits and vegetables?"));
//!
//! assert_eq!(
//!     format!("example.com/{qs}"),
//!     "example.com/?q=%F0%9F%8D%8E%20apple&tasty=true&category=fruits%20and%20vegetables?"
//! );
//! ```
//!
//! Since [`QueryString`] borrows its values, inline temporaries don't live long
//! enough — bind them to a variable first, or use [`QueryStringOwned`]:
//!
//! ```
//! use query_string_builder::QueryStringOwned;
//!
//! let qs = QueryStringOwned::new()
//!     .with("answer", 42)
//!     .with("works", true);
//!
//! assert_eq!(format!("example.com/{qs}"), "example.com/?answer=42&works=true");
//! ```
//!
//! ## `no_std`
//!
//! The crate is `#![no_std]`. The default `alloc` feature enables
//! [`QueryStringOwned`], the [`Vec`](alloc::vec::Vec)-backed default storage of
//! [`QueryString`] and the helpers rendering into a
//! [`String`](alloc::string::String). Without it, build a [`QueryString`] on
//! fixed-capacity [`InlinePairs`] (or any other [`PairStorage`]) and render it
//! into any [`core::fmt::Write`] sink:
//!
//! ```
//! use core::fmt::Write;
//! use query_string_builder::{InlinePairs, QueryString};
//!
//! let answer = 42;
//! let qs = QueryString::with_storage(InlinePairs::<2>::new())
//!     .with("q", "apple")
//!     .with("answer", &answer);
//!
//! # let mut out = String::new();
//! write!(out, "{qs}").unwrap();
//! assert_eq!(out, "?q=apple&answer=42");
//! ```

#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

#[cfg(feature = "alloc")]
extern crate alloc;

mod borrowed;
mod encode;
#[cfg(feature = "alloc")]
mod owned;
mod storage;

use percent_encoding::{AsciiSet, CONTROLS};

pub use borrowed::{IntoPart, Part, QueryString};
#[cfg(feature = "alloc")]
pub use owned::QueryStringOwned;
pub use storage::{CapacityError, InlinePairs, Pair, PairStorage};

// Runs the README's code blocks as doctests so they cannot drift from the API.
// They use the `Vec`-backed builder and `QueryStringOwned`, hence `alloc`.
#[doc = include_str!("../README.md")]
#[cfg(all(doctest, feature = "alloc"))]
pub struct ReadmeDoctests;

/// https://url.spec.whatwg.org/#query-percent-encode-set
pub(crate) const QUERY: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    // The following values are not strictly required by RFC 3986 but could help resolving recursion
    // where a URL is passed as a value. In these cases, occurrences of equal signs and ampersands
    // could break parsing.
    // By a similar logic, encoding the percent sign helps to resolve ambiguity.
    // The plus sign is also added to the set as to not confuse it with a space.
    .add(b'%')
    .add(b'&')
    .add(b'=')
    .add(b'+')
    // RFC 3986 does not allow these characters unescaped in a query, and strict servers reject them.
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');
