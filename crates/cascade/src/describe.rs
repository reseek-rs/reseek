//! How a type appears in a configuration: the [`Cascade`] trait, implemented by
//! `#[derive(Cascade)]` for sections and here for the std types that are leaves.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

/// What kind of value a leaf key holds; env vars and command-line values are read as this kind.
/// Written as its lowercase name, a list as `{ "list": <kind of each element> }`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Kind {
  /// `true` or `false`, in any case from an env var or flag
  Bool,
  /// a whole number
  Integer,
  /// a number with a fraction
  Float,
  /// text, kept as written
  String,
  /// written as a human-readable string such as `"15m"`; the application's type parses it
  Duration,
  /// a byte count, written as an integer or a string such as `"10 MiB"`; the application's type
  /// parses it
  Size,
  /// a list, replaced whole by the layer that sets it
  List(Box<Kind>),
  /// a table whose keys the user picks, replaced whole by the layer that sets it, but for the
  /// entries it holds by default, which a file's table is laid over
  Map,
  /// a table that is an element of a list
  Table,
}

/// When a changed value takes effect in a running application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Apply {
  /// at once
  #[default]
  Live,
  /// when the application next reconnects to whatever the value configures
  Reconnect,
  /// when the application restarts; until then it runs with the value it started with
  Restart,
}

/// A type that can be a field of a configuration struct: a section (a struct deriving
/// `Cascade`) or a leaf.
///
/// Implemented for `bool`, the integer and float types, `String`, `PathBuf`, the `std::net`
/// address types, `std::time::Duration`, and `Vec` and `Option` of those. A leaf type of the
/// application's own either implements it with [`Shape::leaf`], or with [`Shape::choice`] for
/// an enum written as one of a fixed set of names, or is given `#[cascade(kind = "...")]` where
/// it is used.
#[diagnostic::on_unimplemented(
  message = "`{Self}` is neither a section nor a known leaf of a configuration",
  note = "derive Cascade on a section, mark a map `#[cascade(user_keyed)]`, or name a leaf's kind \
          with `#[cascade(kind = \"...\")]`"
)]
pub trait Cascade {
  /// How the type appears in a configuration.
  fn shape() -> Shape;
}

/// How a type appears in a configuration: a leaf of one [`Kind`], or a section of fields.
#[derive(Clone, Debug)]
pub struct Shape(pub(crate) Inner);

#[derive(Clone, Debug)]
pub(crate) enum Inner {
  /// `entries` are the fields of each element when the leaf is a list of tables or a
  /// user-keyed map of tables; `choices` the names a value is one of, when it is one of a
  /// fixed set
  Leaf {
    kind: Kind,
    entries: Vec<Node>,
    choices: Option<&'static [&'static str]>,
  },
  Section(Vec<Node>),
}

impl Shape {
  /// A leaf of `kind`.
  pub fn leaf(kind: Kind) -> Self {
    Self(Inner::Leaf {
      kind,
      entries: Vec::new(),
      choices: None,
    })
  }

  /// A string leaf whose value is one of `names`, such as an enum written by name.
  pub fn choice(names: &'static [&'static str]) -> Self {
    Self(Inner::Leaf {
      kind: Kind::String,
      entries: Vec::new(),
      choices: Some(names),
    })
  }
}

/// A field as the derive describes it, before the schema adds its full key and default.
#[derive(Clone, Debug)]
#[doc(hidden)]
pub struct Node {
  pub(crate) key: String,
  pub(crate) kind: Kind,
  pub(crate) env: Option<String>,
  pub(crate) env_aliases: Vec<String>,
  pub(crate) long: Option<String>,
  pub(crate) short: Option<char>,
  pub(crate) negated: bool,
  pub(crate) apply: Option<Apply>,
  pub(crate) secret: bool,
  pub(crate) path: bool,
  pub(crate) order: bool,
  pub(crate) doc: String,
  pub(crate) entries: Vec<Node>,
  /// what an entry of a user-keyed map holds until something sets its fields
  pub(crate) entry_defaults: serde_json::Value,
  pub(crate) choices: Option<&'static [&'static str]>,
}

impl Node {
  /// # Panics
  ///
  /// When the flag of a field that is not a boolean is `negated`, a field that is not a string
  /// is a `path`, or one that is not a list of strings is an `order`.
  fn leaf(attrs: &private::Attrs, kind: Kind, entries: Vec<Node>) -> Self {
    assert!(
      !attrs.negated || kind == Kind::Bool,
      "`{}` is not a boolean: only a boolean's flag can turn it off",
      attrs.name
    );
    assert!(
      !attrs.path || kind == Kind::String,
      "`{}` is not a string: only a string can be a path",
      attrs.name
    );
    assert!(
      !attrs.order || kind == Kind::List(Box::new(Kind::String)),
      "`{}` is not a list of strings: only a list of names can be an order",
      attrs.name
    );
    Self {
      choices: None,
      key: attrs.name.to_string(),
      kind,
      env: attrs.env.map(str::to_string),
      env_aliases: attrs.env_aliases.iter().map(|a| a.to_string()).collect(),
      long: attrs.long.map(str::to_string),
      short: attrs.short,
      negated: attrs.negated,
      apply: attrs.apply,
      secret: attrs.secret,
      path: attrs.path,
      order: attrs.order,
      doc: attrs.doc.to_string(),
      entries,
      entry_defaults: serde_json::Value::Null,
    }
  }

  /// This node as a field of the section `section`, which passes its apply class and secrecy
  /// down to fields that do not set their own.
  fn under(mut self, section: &private::Attrs) -> Self {
    self.key = format!("{}.{}", section.name, self.key);
    self.apply = self.apply.or(section.apply);
    self.secret |= section.secret;
    self
  }
}

/// What the derive's generated code calls; not part of the public interface.
#[doc(hidden)]
pub mod private {
  use super::{Apply, Cascade, Inner, Kind, Node, Shape};

  pub use serde;

  /// The attributes of one field, as the derive read them.
  pub struct Attrs {
    pub name: &'static str,
    pub env: Option<&'static str>,
    pub env_aliases: &'static [&'static str],
    pub long: Option<&'static str>,
    pub short: Option<char>,
    /// the flag turns a boolean off
    pub negated: bool,
    pub apply: Option<Apply>,
    pub secret: bool,
    /// the value is a filesystem path
    pub path: bool,
    /// the value is a list of distinct names whose order is what it sets
    pub order: bool,
    pub doc: &'static str,
  }

  /// A map whose keys the user picks.
  pub trait UserKeyed {
    /// the type of each entry, whose default is what a new entry holds
    type Value: Cascade + Default + serde::Serialize;
  }

  impl<V: Cascade + Default + serde::Serialize> UserKeyed for std::collections::BTreeMap<String, V> {
    type Value = V;
  }

  impl<V: Cascade + Default + serde::Serialize, S> UserKeyed
    for std::collections::HashMap<String, V, S>
  {
    type Value = V;
  }

  /// Adds a field whose type says whether it is a leaf or a section.
  ///
  /// # Panics
  ///
  /// When a section is given an env var, a flag or `path`; those go on its leaves. When the
  /// flag of a leaf that is not a boolean is `negated`, or a leaf that is not a string is a
  /// `path`.
  pub fn push<F: Cascade>(nodes: &mut Vec<Node>, attrs: Attrs) {
    match F::shape().0 {
      Inner::Leaf {
        kind,
        entries,
        choices,
      } => nodes.push(Node {
        choices,
        ..Node::leaf(&attrs, kind, entries)
      }),
      Inner::Section(children) => {
        assert!(
          attrs.env.is_none() && attrs.long.is_none() && attrs.env_aliases.is_empty(),
          "`{}` is a section: env vars and flags go on its fields",
          attrs.name
        );
        assert!(
          !attrs.path,
          "`{}` is a section: `path` goes on its fields",
          attrs.name
        );
        assert!(
          !attrs.order,
          "`{}` is a section: `order` is for a list of names",
          attrs.name
        );
        nodes.extend(children.into_iter().map(|child| child.under(&attrs)));
      }
    }
  }

  /// Adds a leaf whose kind the attributes name.
  ///
  /// # Panics
  ///
  /// When the flag of a leaf that is not a boolean is `negated`, or a leaf that is not a string
  /// is a `path`.
  pub fn push_kind(nodes: &mut Vec<Node>, kind: Kind, attrs: Attrs) {
    nodes.push(Node::leaf(&attrs, kind, Vec::new()));
  }

  /// Adds a map whose keys the user picks, tracked as one value.
  ///
  /// # Panics
  ///
  /// When an entry's default does not serialize, which takes a `Serialize` of its own that fails.
  pub fn push_keyed<F: UserKeyed>(nodes: &mut Vec<Node>, attrs: Attrs) {
    let entries = match <F::Value as Cascade>::shape().0 {
      Inner::Section(children) => children,
      Inner::Leaf { .. } => Vec::new(),
    };
    let defaults = serde_json::to_value(F::Value::default())
      .unwrap_or_else(|e| panic!("the default of `{}` does not serialize: {e}", attrs.name));
    nodes.push(Node {
      entry_defaults: defaults,
      ..Node::leaf(&attrs, Kind::Map, entries)
    });
  }

  /// The shape of a struct with these fields. `prefixes` are `(from, to)` pairs: every env var
  /// named `from...` is also read as `to...`, after the aliases the field names itself.
  pub fn section(mut nodes: Vec<Node>, prefixes: &[(&str, &str)]) -> Shape {
    for node in &mut nodes {
      let Some(env) = &node.env else {
        continue;
      };
      for (from, to) in prefixes {
        if let Some(rest) = env.strip_prefix(from) {
          let alias = format!("{to}{rest}");
          if !node.env_aliases.contains(&alias) {
            node.env_aliases.push(alias);
          }
        }
      }
    }
    Shape(Inner::Section(nodes))
  }
}

macro_rules! leaves {
  ($kind:ident: $($ty:ty),*) => {
    $(impl Cascade for $ty {
      fn shape() -> Shape {
        Shape::leaf(Kind::$kind)
      }
    })*
  };
}

leaves!(Bool: bool);
leaves!(Integer: i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);
leaves!(Float: f32, f64);
leaves!(String: String, PathBuf, IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr);
leaves!(Duration: Duration);

impl<T: Cascade> Cascade for Vec<T> {
  fn shape() -> Shape {
    let (item, entries) = match T::shape().0 {
      Inner::Leaf { kind, entries, .. } => (kind, entries),
      Inner::Section(fields) => (Kind::Table, fields),
    };
    Shape(Inner::Leaf {
      kind: Kind::List(Box::new(item)),
      entries,
      choices: None,
    })
  }
}

/// An optional value has the shape of the value; `None` is written as null.
impl<T: Cascade> Cascade for Option<T> {
  fn shape() -> Shape {
    T::shape()
  }
}
