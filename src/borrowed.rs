//! The borrowing, zero-allocation query string builder.

#[cfg(feature = "alloc")]
use crate::QueryStringOwned;
use crate::encode::{EncodeWriter, encoded_len, encoded_str_len, write_encoded};
#[cfg(feature = "alloc")]
use crate::storage::InlinePairs;
use crate::storage::{CapacityError, Pair, PairStorage};
#[cfg(feature = "alloc")]
use alloc::{string::String, vec::Vec};
use core::fmt::{self, Debug, Display, Formatter, Write};
use core::marker::PhantomData;

/// A borrowed key or value of a query string pair.
///
/// You usually don't interact with this type directly; it is produced by the
/// [`IntoPart`] conversions accepted by [`QueryString`]'s methods.
#[derive(Clone, Copy)]
pub struct Part<'a>(Repr<'a>);

/// The private representation of a [`Part`].
#[derive(Clone, Copy)]
enum Repr<'a> {
    /// A plain string slice.
    Str(&'a str),
    /// Any other borrowed [`Display`] value, rendered on demand.
    ///
    /// `Sync` makes the builder `Send` and `Sync`.
    Display(&'a (dyn Display + Sync)),
}

impl Display for Part<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.0 {
            Repr::Str(s) => Display::fmt(s, f),
            Repr::Display(d) => Display::fmt(d, f),
        }
    }
}

/// Formats the part like a string literal, exactly as `str`'s [`Debug`]
/// implementation would, without allocating.
impl Debug for Part<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.0 {
            Repr::Str(s) => Debug::fmt(s, f),
            Repr::Display(d) => {
                f.write_char('"')?;
                write!(DebugEscapeWriter { inner: f }, "{d}")?;
                f.write_char('"')
            }
        }
    }
}

/// A [`fmt::Write`] adapter that escapes every chunk written through it the
/// way `str`'s [`Debug`] implementation escapes string contents.
struct DebugEscapeWriter<'f, 'a> {
    inner: &'f mut Formatter<'a>,
}

impl Write for DebugEscapeWriter<'_, '_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            // `str`'s `Debug` escapes like `char::escape_debug`, except that
            // it leaves single quotes alone.
            if c == '\'' {
                self.inner.write_char(c)?;
            } else {
                for escaped in c.escape_debug() {
                    self.inner.write_char(escaped)?;
                }
            }
        }
        Ok(())
    }
}

impl Part<'_> {
    /// An empty string slice.
    pub(crate) const EMPTY: Part<'static> = Part(Repr::Str(""));

    /// Writes this part into the formatter, percent-encoded, without
    /// allocating intermediate strings.
    fn write_encoded_to(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self.0 {
            Repr::Str(s) => EncodeWriter { inner: f }.write_str(s),
            Repr::Display(d) => write_encoded(f, d),
        }
    }

    /// Returns the length of this part once percent-encoded.
    ///
    /// [`Display`] values are formatted into a byte counter, not a buffer.
    fn encoded_len(&self) -> usize {
        match self.0 {
            Repr::Str(s) => encoded_str_len(s),
            Repr::Display(d) => encoded_len(d),
        }
    }
}

/// Conversion into a borrowed query string [`Part`].
///
/// Implemented for `&str` and for `&T` of any [`Display`] type that is
/// [`Sync`], so string literals, `&String`, `&i32`, `&bool` etc. can all be
/// passed to [`QueryString`]'s methods directly.
pub trait IntoPart<'a> {
    /// Performs the conversion.
    fn into_part(self) -> Part<'a>;
}

impl<'a> IntoPart<'a> for &'a str {
    fn into_part(self) -> Part<'a> {
        Part(Repr::Str(self))
    }
}

impl<'a, T: Display + Sync> IntoPart<'a> for &'a T {
    fn into_part(self) -> Part<'a> {
        Part(Repr::Display(self))
    }
}

/// A zero-allocation query string builder for percent encoding key-value pairs.
///
/// This builder borrows all keys and values. Rendering percent-encodes each
/// value on the fly without allocating intermediate strings.
///
/// The pairs are kept in a [`PairStorage`], by default a [`Vec`] — the only
/// allocation the builder makes. Pre-size it with
/// [`with_capacity`](Self::with_capacity), or avoid the heap entirely with
/// fixed-capacity [`inline`](Self::inline) storage or any custom storage via
/// [`with_storage`](Self::with_storage).
///
/// If you need a builder without a lifetime parameter — e.g. to store it in a
/// struct or return it from a function that owns the values — use
/// [`QueryStringOwned`] or convert via [`into_owned`](Self::into_owned).
///
/// The builder is [`Send`] and [`Sync`], so it can be held across an `.await`.
/// Values therefore have to be [`Sync`]; for others, such as `&Rc<T>`, use
/// [`QueryStringOwned`].
///
/// ## Example
///
/// ```
/// use query_string_builder::QueryString;
///
/// let tasty = true;
/// let qs = QueryString::new()
///     .with("q", "apple")
///     .with("tasty", &tasty)
///     .with_opt("category", Some("fruits and vegetables"));
///
/// assert_eq!(
///     format!("https://example.com/{qs}"),
///     "https://example.com/?q=apple&tasty=true&category=fruits%20and%20vegetables"
/// );
/// ```
///
/// ## Borrowing footgun
///
/// Because the builder borrows its values, temporaries created inline do not
/// live long enough — bind them to a variable first:
///
/// ```compile_fail
/// use query_string_builder::QueryString;
///
/// let qs = QueryString::new().with("answer", &42.to_string()); // temporary dropped here
/// println!("{qs}");
/// ```
///
/// ```
/// use query_string_builder::QueryString;
///
/// let answer = 42.to_string();
/// let qs = QueryString::new().with("answer", &answer);
/// assert_eq!(qs.to_string(), "?answer=42");
/// ```
#[cfg(feature = "alloc")]
#[derive(Clone)]
pub struct QueryString<'a, S = Vec<Pair<'a>>> {
    pairs: S,
    _pairs: PhantomData<Pair<'a>>,
}

/// A zero-allocation query string builder for percent encoding key-value pairs.
///
/// Without the `alloc` feature there is no default storage; create the
/// builder with [`with_storage`](Self::with_storage), e.g. on
/// [`InlinePairs`](crate::InlinePairs).
#[cfg(not(feature = "alloc"))]
#[derive(Clone)]
pub struct QueryString<'a, S> {
    pairs: S,
    _pairs: PhantomData<Pair<'a>>,
}

// Only the `Vec`-backed builder is `Default`, so `QueryString::default()`
// keeps resolving without type annotations.
#[cfg(feature = "alloc")]
impl Default for QueryString<'_> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "alloc")]
impl<'a> QueryString<'a> {
    /// Creates a new, empty query string builder backed by a [`Vec`].
    ///
    /// This does not allocate until the first pair is added.
    pub const fn new() -> Self {
        Self::with_storage(Vec::new())
    }

    /// Creates a new, empty query string builder with room for at least
    /// `capacity` pairs before reallocating.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let qs = QueryString::with_capacity(2)
    ///     .with("q", "apple")
    ///     .with("category", "fruits");
    /// assert_eq!(qs.to_string(), "?q=apple&category=fruits");
    /// ```
    pub fn with_capacity(capacity: usize) -> Self {
        Self::with_storage(Vec::with_capacity(capacity))
    }

    /// Creates a new, empty query string builder holding up to `N` pairs
    /// inline, without any heap allocation.
    ///
    /// Adding more than `N` pairs through [`with`](QueryString::with) or
    /// [`push`](QueryString::push) panics; use
    /// [`try_with`](QueryString::try_with) or
    /// [`try_push`](QueryString::try_push) to handle a full builder.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let answer = 42;
    /// let qs = QueryString::inline::<2>()
    ///     .with("q", "🍎 apple")
    ///     .with("answer", &answer);
    ///
    /// assert_eq!(qs.to_string(), "?q=%F0%9F%8D%8E%20apple&answer=42");
    /// ```
    pub const fn inline<const N: usize>() -> QueryString<'a, InlinePairs<'a, N>> {
        QueryString::with_storage(InlinePairs::new())
    }
}

impl<'a, S: PairStorage<'a>> QueryString<'a, S> {
    /// Creates a query string builder on top of the given pair storage.
    ///
    /// Pairs already present in `storage` are kept.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::{InlinePairs, QueryString};
    ///
    /// let qs = QueryString::with_storage(InlinePairs::<4>::new()).with("q", "apple");
    /// assert_eq!(qs.to_string(), "?q=apple");
    /// ```
    pub const fn with_storage(storage: S) -> Self {
        Self {
            pairs: storage,
            _pairs: PhantomData,
        }
    }

    /// Appends a key-value pair to the query string.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let answer = 42;
    /// let qs = QueryString::new()
    ///     .with("q", "🍎 apple")
    ///     .with("category", "fruits and vegetables")
    ///     .with("answer", &answer);
    ///
    /// assert_eq!(
    ///     format!("https://example.com/{qs}"),
    ///     "https://example.com/?q=%F0%9F%8D%8E%20apple&category=fruits%20and%20vegetables&answer=42"
    /// );
    /// ```
    ///
    /// ## Panics
    ///
    /// Panics if fixed-capacity storage is full.
    #[doc(alias = "with_value")]
    #[must_use]
    #[track_caller]
    pub fn with<K, V>(mut self, key: K, value: V) -> Self
    where
        K: IntoPart<'a>,
        V: IntoPart<'a>,
    {
        self.push(key, value);
        self
    }

    /// Appends a key-value pair to the query string, or fails if
    /// fixed-capacity storage is full.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::{CapacityError, QueryString};
    ///
    /// # fn main() -> Result<(), CapacityError> {
    /// let qs = QueryString::inline::<1>().try_with("q", "apple")?;
    /// assert_eq!(qs.to_string(), "?q=apple");
    /// assert!(qs.try_with("full", "yes").is_err());
    /// # Ok(())
    /// # }
    /// ```
    pub fn try_with<K, V>(mut self, key: K, value: V) -> Result<Self, CapacityError>
    where
        K: IntoPart<'a>,
        V: IntoPart<'a>,
    {
        self.try_push(key, value)?;
        Ok(self)
    }

    /// Appends a key-value pair to the query string if the value exists.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let works = true;
    /// let qs = QueryString::new()
    ///     .with_opt("q", Some("🍎 apple"))
    ///     .with_opt("f", None::<&str>)
    ///     .with_opt("category", Some("fruits and vegetables"))
    ///     .with_opt("works", Some(&works));
    ///
    /// assert_eq!(
    ///     format!("https://example.com/{qs}"),
    ///     "https://example.com/?q=%F0%9F%8D%8E%20apple&category=fruits%20and%20vegetables&works=true"
    /// );
    /// ```
    ///
    /// ## Panics
    ///
    /// Panics if fixed-capacity storage is full and the value exists.
    #[doc(alias = "with_opt_value")]
    #[must_use]
    #[track_caller]
    pub fn with_opt<K, V>(self, key: K, value: Option<V>) -> Self
    where
        K: IntoPart<'a>,
        V: IntoPart<'a>,
    {
        if let Some(value) = value {
            self.with(key, value)
        } else {
            self
        }
    }

    /// Appends a key-value pair to the query string.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let mut qs = QueryString::new();
    /// qs.push("q", "apple");
    /// qs.push("category", "fruits and vegetables");
    ///
    /// assert_eq!(
    ///     format!("https://example.com/{qs}"),
    ///     "https://example.com/?q=apple&category=fruits%20and%20vegetables"
    /// );
    /// ```
    ///
    /// ## Panics
    ///
    /// Panics if fixed-capacity storage is full.
    #[track_caller]
    pub fn push<K, V>(&mut self, key: K, value: V) -> &mut Self
    where
        K: IntoPart<'a>,
        V: IntoPart<'a>,
    {
        match self.try_push(key, value) {
            Ok(this) => this,
            Err(CapacityError) => panic!("{CapacityError}"),
        }
    }

    /// Appends a key-value pair to the query string, or fails if
    /// fixed-capacity storage is full.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::{CapacityError, QueryString};
    ///
    /// let mut qs = QueryString::inline::<1>();
    /// assert!(qs.try_push("q", "apple").is_ok());
    /// assert_eq!(qs.try_push("full", "yes").err(), Some(CapacityError));
    /// assert_eq!(qs.to_string(), "?q=apple");
    /// ```
    pub fn try_push<K, V>(&mut self, key: K, value: V) -> Result<&mut Self, CapacityError>
    where
        K: IntoPart<'a>,
        V: IntoPart<'a>,
    {
        self.pairs
            .try_push((key.into_part(), value.into_part()))
            .map_err(|_| CapacityError)?;
        Ok(self)
    }

    /// Appends a key-value pair to the query string if the value exists.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let mut qs = QueryString::new();
    /// qs.push_opt("q", None::<&str>);
    /// qs.push_opt("q", Some("🍎 apple"));
    ///
    /// assert_eq!(
    ///     format!("https://example.com/{qs}"),
    ///     "https://example.com/?q=%F0%9F%8D%8E%20apple"
    /// );
    /// ```
    ///
    /// ## Panics
    ///
    /// Panics if fixed-capacity storage is full and the value exists.
    #[track_caller]
    pub fn push_opt<K, V>(&mut self, key: K, value: Option<V>) -> &mut Self
    where
        K: IntoPart<'a>,
        V: IntoPart<'a>,
    {
        if let Some(value) = value {
            self.push(key, value)
        } else {
            self
        }
    }

    /// Determines the number of key-value pairs currently in the builder.
    pub fn len(&self) -> usize {
        self.pairs.as_slice().len()
    }

    /// Determines if the builder is currently empty.
    pub fn is_empty(&self) -> bool {
        self.pairs.as_slice().is_empty()
    }

    /// Appends another query string builder's values.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let mut qs = QueryString::new().with("q", "apple");
    /// let more = QueryString::new().with("q", "pear");
    ///
    /// qs.append(more);
    ///
    /// assert_eq!(
    ///     format!("https://example.com/{qs}"),
    ///     "https://example.com/?q=apple&q=pear"
    /// );
    /// ```
    ///
    /// The other builder may use a different storage type.
    ///
    /// ## Panics
    ///
    /// Panics if fixed-capacity storage runs full.
    #[track_caller]
    pub fn append<T: PairStorage<'a>>(&mut self, other: QueryString<'a, T>) {
        for &pair in other.pairs.as_slice() {
            if self.pairs.try_push(pair).is_err() {
                panic!("{CapacityError}");
            }
        }
    }

    /// Appends another query string builder's values, consuming both types.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let qs = QueryString::new().with("q", "apple");
    /// let more = QueryString::new().with("q", "pear");
    ///
    /// let qs = qs.append_into(more);
    ///
    /// assert_eq!(
    ///     format!("https://example.com/{qs}"),
    ///     "https://example.com/?q=apple&q=pear"
    /// );
    /// ```
    ///
    /// ## Panics
    ///
    /// Panics if fixed-capacity storage runs full.
    #[must_use]
    #[track_caller]
    pub fn append_into<T: PairStorage<'a>>(mut self, other: QueryString<'a, T>) -> Self {
        self.append(other);
        self
    }

    #[cfg(feature = "alloc")]
    /// Converts this borrowing builder into a [`QueryStringOwned`] by rendering
    /// it once into the owned builder's buffer.
    ///
    /// Useful for building cheaply with borrows and then storing or returning
    /// the result past the borrows' lifetimes.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::{QueryString, QueryStringOwned};
    ///
    /// let qs: QueryStringOwned = {
    ///     let q = String::from("apple");
    ///     QueryString::new().with("q", &q).into_owned()
    /// };
    ///
    /// assert_eq!(qs.to_string(), "?q=apple");
    /// ```
    pub fn into_owned(self) -> QueryStringOwned {
        let mut buf = String::new();
        self.write_into(&mut buf);
        QueryStringOwned::from_rendered(buf, self.len())
    }

    /// Returns the length of the rendered query string in bytes, including
    /// the leading `?`.
    ///
    /// This does not allocate: string slices are measured directly, and other
    /// [`Display`] values are formatted into a byte counter. It is exact as
    /// long as each value renders the same way every time it is formatted.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let answer = 42;
    /// let qs = QueryString::new().with("q", "a b").with("answer", &answer);
    /// assert_eq!(qs.encoded_len(), "?q=a%20b&answer=42".len());
    /// assert_eq!(QueryString::new().encoded_len(), 0);
    /// ```
    pub fn encoded_len(&self) -> usize {
        let pairs = self.pairs.as_slice();
        if pairs.is_empty() {
            return 0;
        }
        // The leading '?', one '=' per pair and one '&' between pairs.
        let separators = 2 * pairs.len();
        pairs
            .iter()
            .map(|(key, value)| key.encoded_len() + value.encoded_len())
            .sum::<usize>()
            + separators
    }

    #[cfg(feature = "alloc")]
    /// Appends the rendered query string to `out`, reserving the exact
    /// required capacity up front.
    ///
    /// Unlike `format!` or [`ToString::to_string`](alloc::string::ToString::to_string), which grow the target
    /// string as they go, this reallocates `out` at most once.
    ///
    /// ## Panics
    ///
    /// Panics if a [`Display`] implementation of a key or value returns an
    /// error, just like [`ToString::to_string`](alloc::string::ToString::to_string) does.
    ///
    /// ## Example
    ///
    /// ```
    /// use query_string_builder::QueryString;
    ///
    /// let mut url = String::from("https://example.com/");
    /// QueryString::new().with("q", "apple").write_into(&mut url);
    /// assert_eq!(url, "https://example.com/?q=apple");
    /// ```
    pub fn write_into(&self, out: &mut String) {
        out.reserve(self.encoded_len());
        write!(out, "{self}").expect("a Display implementation returned an error unexpectedly");
    }
}

impl<'a, S: PairStorage<'a>> Display for QueryString<'a, S> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let pairs = self.pairs.as_slice();
        if pairs.is_empty() {
            return Ok(());
        }
        f.write_char('?')?;
        for (i, (key, value)) in pairs.iter().enumerate() {
            if i > 0 {
                f.write_char('&')?;
            }
            key.write_encoded_to(f)?;
            f.write_char('=')?;
            value.write_encoded_to(f)?;
        }
        Ok(())
    }
}

impl<'a, S: PairStorage<'a>> Debug for QueryString<'a, S> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(
                self.pairs
                    .as_slice()
                    .iter()
                    .map(|(key, value)| (key, value)),
            )
            .finish()
    }
}

/// Tests that only need `core`, run with and without the `alloc` feature.
#[cfg(test)]
mod core_tests {
    use super::*;
    use crate::InlinePairs;

    /// A fixed-size `fmt::Write` sink, standing in for a `no_std` buffer.
    struct FixedBuf {
        bytes: [u8; 64],
        len: usize,
    }

    impl Write for FixedBuf {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            let end = self.len + s.len();
            self.bytes
                .get_mut(self.len..end)
                .ok_or(fmt::Error)?
                .copy_from_slice(s.as_bytes());
            self.len = end;
            Ok(())
        }
    }

    #[test]
    fn test_inline_storage_into_fixed_buffer() {
        let answer = 42;
        let qs = QueryString::with_storage(InlinePairs::<2>::new())
            .with("q", "🍎 apple")
            .with("answer", &answer);

        let mut out = FixedBuf {
            bytes: [0; 64],
            len: 0,
        };
        write!(out, "{qs}").unwrap();
        let rendered = core::str::from_utf8(&out.bytes[..out.len]).unwrap();
        assert_eq!(rendered, "?q=%F0%9F%8D%8E%20apple&answer=42");
        assert_eq!(qs.encoded_len(), rendered.len());
    }

    #[test]
    fn test_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>(_: &T) {}

        let answer = 42;
        assert_send_sync(
            &QueryString::with_storage(InlinePairs::<1>::new()).with("answer", &answer),
        );
        #[cfg(feature = "alloc")]
        assert_send_sync(&QueryString::new().with("answer", &answer));
    }

    #[test]
    fn test_try_with_success() {
        let qs = QueryString::with_storage(InlinePairs::<2>::new())
            .try_with("a", "1")
            .and_then(|qs| qs.try_with("b", "2"))
            .unwrap();
        assert_eq!(qs.len(), 2);
        assert_eq!(qs.encoded_len(), "?a=1&b=2".len());
    }

    #[test]
    fn test_part_display_is_unencoded() {
        struct Collect(String);
        impl Write for Collect {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0.push_str(s);
                Ok(())
            }
        }

        let answer = 42;
        let mut out = Collect(String::new());
        write!(out, "{}|{}", "a b".into_part(), (&answer).into_part()).unwrap();
        assert_eq!(out.0, "a b|42");
    }

    #[test]
    fn test_inline_storage_full() {
        let qs = QueryString::with_storage(InlinePairs::<1>::new()).with("a", "1");
        assert_eq!(qs.try_with("b", "2").err(), Some(CapacityError));
    }
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;

    #[test]
    fn test_empty() {
        let qs = QueryString::new();
        assert_eq!(qs.to_string(), "");
        assert_eq!(qs.len(), 0);
        assert!(qs.is_empty());
    }

    #[test]
    fn test_simple() {
        let tasty = true;
        let weight = 99.9;
        let qs = QueryString::new()
            .with("q", "apple???")
            .with("category", "fruits and vegetables")
            .with("tasty", &tasty)
            .with("weight", &weight);
        assert_eq!(
            qs.to_string(),
            "?q=apple???&category=fruits%20and%20vegetables&tasty=true&weight=99.9"
        );
        assert_eq!(qs.len(), 4);
        assert!(!qs.is_empty());
    }

    #[test]
    fn test_encoding() {
        let qs = QueryString::new()
            .with("q", "Grünkohl")
            .with("category", "Gemüse");
        assert_eq!(qs.to_string(), "?q=Gr%C3%BCnkohl&category=Gem%C3%BCse");
    }

    #[test]
    fn test_emoji() {
        let qs = QueryString::new().with("q", "🥦").with("🍽️", "🍔🍕");
        assert_eq!(
            qs.to_string(),
            "?q=%F0%9F%A5%A6&%F0%9F%8D%BD%EF%B8%8F=%F0%9F%8D%94%F0%9F%8D%95"
        );
    }

    #[test]
    fn test_optional() {
        let tasty = true;
        let weight = 99.9;
        let qs = QueryString::new()
            .with("q", "celery")
            .with_opt("taste", None::<&str>)
            .with_opt("category", Some("fruits and vegetables"))
            .with_opt("tasty", Some(&tasty))
            .with_opt("weight", Some(&weight));
        assert_eq!(
            qs.to_string(),
            "?q=celery&category=fruits%20and%20vegetables&tasty=true&weight=99.9"
        );
        assert_eq!(qs.len(), 4); // not five!
    }

    #[test]
    fn test_push_optional() {
        let mut qs = QueryString::new();
        qs.push("a", "apple");
        qs.push_opt("b", None::<&str>);
        qs.push_opt("c", Some("🍎 apple"));

        assert_eq!(
            format!("https://example.com/{qs}"),
            "https://example.com/?a=apple&c=%F0%9F%8D%8E%20apple"
        );
    }

    #[test]
    fn test_append() {
        let qs = QueryString::new().with("q", "apple");
        let more = QueryString::new().with("q", "pear");

        let mut qs = qs.append_into(more);
        qs.append(QueryString::new().with("answer", "42"));

        assert_eq!(
            format!("https://example.com/{qs}"),
            "https://example.com/?q=apple&q=pear&answer=42"
        );
    }

    #[test]
    fn test_characters() {
        let tests = vec![
            ("space", " ", "%20"),
            ("double_quote", "\"", "%22"),
            ("hash", "#", "%23"),
            ("less_than", "<", "%3C"),
            ("equals", "=", "%3D"),
            ("greater_than", ">", "%3E"),
            ("percent", "%", "%25"),
            ("ampersand", "&", "%26"),
            ("plus", "+", "%2B"),
            //
            ("dollar", "$", "$"),
            ("single_quote", "'", "'"),
            ("comma", ",", ","),
            ("forward_slash", "/", "/"),
            ("colon", ":", ":"),
            ("semicolon", ";", ";"),
            ("question_mark", "?", "?"),
            ("at", "@", "@"),
            ("left_bracket", "[", "%5B"),
            ("backslash", "\\", "%5C"),
            ("right_bracket", "]", "%5D"),
            ("caret", "^", "%5E"),
            ("underscore", "_", "_"),
            ("grave", "`", "%60"),
            ("left_curly", "{", "%7B"),
            ("pipe", "|", "%7C"),
            ("right_curly", "}", "%7D"),
        ];

        let mut qs = QueryString::new();
        for (key, value, _) in &tests {
            qs.push(*key, *value);
        }

        let mut expected = String::new();
        for (i, (key, _, value)) in tests.iter().enumerate() {
            if i > 0 {
                expected.push('&');
            }
            expected.push_str(&format!("{key}={value}"));
        }

        assert_eq!(
            format!("https://example.com/{qs}"),
            format!("https://example.com/?{expected}")
        );
    }

    #[test]
    fn test_non_string_refs() {
        let count = 12i32;
        let tasty = true;
        let weight = 99.9f64;
        let owned_string = String::from("kale");
        let qs = QueryString::new()
            .with("count", &count)
            .with("tasty", &tasty)
            .with("weight", &weight)
            .with("q", &owned_string);
        assert_eq!(qs.to_string(), "?count=12&tasty=true&weight=99.9&q=kale");
    }

    #[test]
    fn test_into_owned() {
        let owned = {
            let q = String::from("Grünkohl");
            QueryString::new().with("q", &q).into_owned()
        };
        assert_eq!(owned.to_string(), "?q=Gr%C3%BCnkohl");
        assert_eq!(owned.len(), 1);
    }

    #[test]
    fn test_encoded_len_matches_rendering() {
        let count = 12i32;
        let weight = 99.9f64;
        let qs = QueryString::new()
            .with("q", "Grünkohl & more")
            .with("count", &count)
            .with(&weight, "=");
        assert_eq!(qs.encoded_len(), qs.to_string().len());
    }

    #[test]
    fn test_write_into_appends() {
        let tasty = true;
        let mut url = String::from("https://example.com/");
        QueryString::inline::<1>()
            .with("tasty", &tasty)
            .write_into(&mut url);
        assert_eq!(url, "https://example.com/?tasty=true");

        let mut url = String::from("unchanged");
        QueryString::new().write_into(&mut url);
        assert_eq!(url, "unchanged");
    }

    #[test]
    fn test_into_owned_exact_capacity_display() {
        let answer = 42;
        let qs = QueryString::new().with("q", "a b").with("answer", &answer);
        let rendered = qs.to_string();
        let owned = qs.into_owned();
        assert_eq!(owned.capacity(), rendered.len());
    }

    #[test]
    fn test_into_owned_exact_capacity() {
        let qs = QueryString::new()
            .with("q", "apple???")
            .with("category", "fruits and vegetables");
        let rendered = qs.to_string();
        let owned = qs.into_owned();
        assert_eq!(owned.as_str(), rendered);
        assert_eq!(owned.capacity(), rendered.len());
    }

    #[test]
    fn test_inline() {
        let tasty = true;
        let qs = QueryString::inline::<3>()
            .with("q", "Grünkohl")
            .with_opt("color", None::<&str>)
            .with("tasty", &tasty);
        assert_eq!(qs.to_string(), "?q=Gr%C3%BCnkohl&tasty=true");
        assert_eq!(qs.len(), 2);
        assert_eq!(format!("{qs:?}"), r#"{"q": "Grünkohl", "tasty": "true"}"#);
    }

    #[test]
    fn test_inline_empty() {
        let qs = QueryString::inline::<0>();
        assert_eq!(qs.to_string(), "");
        assert!(qs.is_empty());
    }

    #[test]
    #[should_panic(expected = "query string pair storage is full")]
    fn test_inline_overflow_panics() {
        let _ = QueryString::inline::<1>().with("a", "1").with("b", "2");
    }

    #[test]
    fn test_inline_try_push_full() {
        let mut qs = QueryString::inline::<1>();
        qs.try_push("a", "1").unwrap();
        assert_eq!(qs.try_push("b", "2").err(), Some(CapacityError));
        assert_eq!(qs.to_string(), "?a=1");
    }

    #[test]
    fn test_append_across_storage() {
        let mut qs = QueryString::inline::<3>().with("a", "1");
        qs.append(QueryString::new().with("b", "2").with("c", "3"));
        assert_eq!(qs.to_string(), "?a=1&b=2&c=3");

        let qs = QueryString::new().append_into(qs);
        assert_eq!(qs.to_string(), "?a=1&b=2&c=3");
    }

    #[test]
    #[should_panic(expected = "query string pair storage is full")]
    fn test_append_overflow_panics() {
        let mut qs = QueryString::inline::<1>().with("a", "1");
        qs.append(QueryString::new().with("b", "2"));
    }

    #[test]
    fn test_inline_into_owned() {
        let qs = QueryString::inline::<1>().with("q", "a b");
        assert_eq!(qs.into_owned().as_str(), "?q=a%20b");
    }

    #[test]
    fn test_debug() {
        let qs = QueryString::new().with("q", "apple");
        assert_eq!(format!("{qs:?}"), r#"{"q": "apple"}"#);
    }

    #[test]
    fn test_debug_display_values_escaped() {
        struct Quoted;
        impl Display for Quoted {
            fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
                f.write_str(r#"it's "quoted""#)?;
                f.write_str("\n\t")?;
                f.write_str(r"\")
            }
        }

        let answer = 42;
        let qs = QueryString::new()
            .with("answer", &answer)
            .with(&Quoted, r#"s'q""#);
        let expected = format!(
            "{:?}",
            std::collections::BTreeMap::from([
                ("answer".to_string(), "42".to_string()),
                (Quoted.to_string(), r#"s'q""#.to_string()),
            ])
        );
        assert_eq!(format!("{qs:?}"), expected);
    }

    #[test]
    fn test_debug_pretty() {
        let answer = 42;
        let qs = QueryString::new().with("q", "a").with("n", &answer);
        assert_eq!(
            format!("{qs:#?}"),
            r#"{
    "q": "a",
    "n": "42",
}"#
        );
    }

    #[test]
    fn test_part_debug() {
        let tasty = true;
        assert_eq!(format!("{:?}", r#"a"b"#.into_part()), r#""a\"b""#);
        assert_eq!(format!("{:?}", (&tasty).into_part()), r#""true""#);
    }

    #[test]
    fn test_clone_default() {
        let qs = QueryString::default().with("q", "apple");
        let clone = qs.clone();
        assert_eq!(clone.to_string(), qs.to_string());
    }
}
