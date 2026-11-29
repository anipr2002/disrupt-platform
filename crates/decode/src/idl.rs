//! OMG IDL (`omgidl`) and ROS 2 IDL (`ros2idl`), parsed into a [`Schema`].
//!
//! `omgidl` is one IDL text with everything the type needs; types are named in full, as
//! `foxglove::Pose`. `ros2idl` is several `.idl` files as `rosidl` writes them, each after a
//! line of `=` and a line `IDL: pkg/msg/Type`; those two lines are dropped and the rest is
//! read as one text. Its types are named as ROS 2 names them, `pkg/Type`, as `ros2msg`
//! definitions are.
//!
//! What is read: modules; structs, with a base struct; unions; enums, with `@value`;
//! typedefs; constants and the expressions that make them; sequences, bounded or not;
//! arrays of any number of dimensions; strings, bounded or not; and the annotations that
//! change the bytes: `@final`, `@appendable`, `@mutable`, `@extensibility`, `@id`,
//! `@optional`, `@bit_bound`. Other annotations, `#include` and other preprocessor lines,
//! and comments are skipped. Constants declared in a module `Type_Constants`, as `rosidl`
//! writes them, belong to `Type`. Types may be used before they are declared, since
//! `ros2idl` puts a type before its dependencies.

use std::collections::HashMap;
use std::sync::Arc;

use crate::definition::{Constant, Primitive, shown_name};
use crate::schema::{Aggregate, Case, Enum, Extensibility, Member, Schema, Struct, Ty, Union};
use crate::{DecodeError, Value};

/// Typedefs and constants refer to each other no deeper than this.
const DEEPEST: usize = 64;

/// Parses an IDL text and finds the type named `root` in it (`a::b::Type`, or
/// `a/b/Type` as ROS 2 writes it).
pub(crate) fn parse(text: &str, root: &str, ros2: bool) -> Result<Schema, DecodeError> {
    let tokens = lex(text)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        scope: Vec::new(),
        decls: Vec::new(),
        in_angle: false,
    };
    parser.definitions()?;
    if let Some(token) = parser.tokens.get(parser.pos) {
        return Err(error(token.line, format!("unexpected `{}`", token.tok)));
    }
    let mut schema = Resolver::new(&parser.decls, ros2)?.schema(root)?;
    // Foxglove reads `ros2idl` with its ROS 2 reader, as it reads `ros2msg`.
    schema.rosidl = ros2;
    Ok(schema)
}

fn error(line: usize, reason: impl Into<String>) -> DecodeError {
    DecodeError::Definition {
        line,
        reason: reason.into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Int(i128),
    Float(f64),
    Str(String),
    Char(u32),
    Punct(&'static str),
}

impl std::fmt::Display for Tok {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Tok::Ident(s) => write!(f, "{s}"),
            Tok::Int(i) => write!(f, "{i}"),
            Tok::Float(x) => write!(f, "{x}"),
            Tok::Str(s) => write!(f, "{s:?}"),
            Tok::Char(c) => write!(f, "'{}'", char::from_u32(*c).unwrap_or('?')),
            Tok::Punct(p) => write!(f, "{p}"),
        }
    }
}

#[derive(Debug, Clone)]
struct Token {
    tok: Tok,
    line: usize,
}

const PUNCTS: [&str; 20] = [
    "::", "<<", ">>", "{", "}", "(", ")", "<", ">", "[", "]", ";", ",", ":", "=", "@", "+", "-",
    "*", "/",
];
const MORE_PUNCTS: [&str; 5] = ["%", "|", "&", "^", "~"];

fn lex(text: &str) -> Result<Vec<Token>, DecodeError> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut line = 1;
    let mut line_start = true;
    let mut after_separator = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'\n' {
            line += 1;
            line_start = true;
            i += 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let rest_of_line = || {
            let end = text[i..].find('\n').map_or(text.len(), |n| i + n);
            (end, text[i..end].trim_end())
        };
        if line_start {
            line_start = false;
            let (end, this) = rest_of_line();
            // `#include` and the rest of the preprocessor, and `ros2idl`'s separators: a
            // line of `=`, then `IDL: pkg/msg/Type`.
            let separator = this.len() >= 3 && this.bytes().all(|b| b == b'=');
            if c == b'#' || separator || (after_separator && this.starts_with("IDL:")) {
                after_separator = separator;
                i = end;
                continue;
            }
            after_separator = false;
        }
        if text[i..].starts_with("//") {
            i = rest_of_line().0;
            continue;
        }
        if text[i..].starts_with("/*") {
            let end = text[i + 2..]
                .find("*/")
                .ok_or_else(|| error(line, "a comment is never closed"))?;
            line += text[i..i + 2 + end].matches('\n').count();
            i += end + 4;
            continue;
        }
        let start_line = line;
        let tok = if c.is_ascii_alphabetic() || c == b'_' {
            let len = text[i..]
                .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
                .unwrap_or(text.len() - i);
            let word = &text[i..i + len];
            // Wide literals, L"..." and L'x', are read as narrow ones.
            if word == "L" && matches!(bytes.get(i + 1), Some(b'"' | b'\'')) {
                i += 1;
                continue;
            }
            i += len;
            // An identifier may be escaped with `_` to use a keyword's name.
            Tok::Ident(word.strip_prefix('_').unwrap_or(word).to_string())
        } else if c.is_ascii_digit()
            || (c == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            let (tok, len) =
                number(&text[i..]).ok_or_else(|| error(line, "a number cannot be read"))?;
            i += len;
            tok
        } else if c == b'"' {
            let (s, len) =
                quoted(&text[i..], b'"').ok_or_else(|| error(line, "a string is never closed"))?;
            i += len;
            // Adjacent strings are one string.
            if let Some(Token {
                tok: Tok::Str(previous),
                ..
            }) = tokens.last_mut()
            {
                previous.push_str(&s);
                continue;
            }
            Tok::Str(s)
        } else if c == b'\'' {
            let (s, len) = quoted(&text[i..], b'\'')
                .ok_or_else(|| error(line, "a character is never closed"))?;
            i += len;
            Tok::Char(s.chars().next().map_or(0, u32::from))
        } else {
            let punct = PUNCTS
                .iter()
                .chain(MORE_PUNCTS.iter())
                .find(|p| text[i..].starts_with(**p))
                .ok_or_else(|| {
                    error(
                        line,
                        format!("`{}` is not IDL", text[i..].chars().next().unwrap_or('?')),
                    )
                })?;
            i += punct.len();
            Tok::Punct(punct)
        };
        tokens.push(Token {
            tok,
            line: start_line,
        });
    }
    Ok(tokens)
}

/// A number at the start of `text`, and how many bytes it took.
fn number(text: &str) -> Option<(Tok, usize)> {
    let bytes = text.as_bytes();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        let len = hex
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(hex.len());
        return Some((
            Tok::Int(i128::from_str_radix(&hex[..len], 16).ok()?),
            len + 2,
        ));
    }
    let mut len = 0;
    let mut float = false;
    while len < bytes.len() {
        match bytes[len] {
            b'0'..=b'9' => len += 1,
            b'.' => {
                float = true;
                len += 1;
            }
            b'e' | b'E' => {
                float = true;
                len += 1;
                if matches!(bytes.get(len), Some(b'+' | b'-')) {
                    len += 1;
                }
            }
            _ => break,
        }
    }
    let digits = &text[..len];
    // A fixed-point literal's `d`, or a float's `f`, says nothing here.
    let suffix = usize::from(matches!(bytes.get(len), Some(b'd' | b'D' | b'f' | b'F')));
    if float || suffix == 1 {
        return Some((Tok::Float(digits.parse().ok()?), len + suffix));
    }
    let value = if digits.len() > 1 && digits.starts_with('0') {
        i128::from_str_radix(&digits[1..], 8).ok()?
    } else {
        digits.parse().ok()?
    };
    Some((Tok::Int(value), len))
}

/// A quoted string or character at the start of `text`, unescaped, and how many bytes it
/// took with its quotes.
fn quoted(text: &str, quote: u8) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut chars = text.char_indices().skip(1);
    while let Some((at, c)) = chars.next() {
        match c {
            _ if c as u32 == u32::from(quote) => return Some((out, at + 1)),
            '\n' => return None,
            '\\' => {
                let (_, escaped) = chars.next()?;
                out.push(match escaped {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    '0' => '\0',
                    'x' => {
                        let mut value = 0u32;
                        for _ in 0..2 {
                            let digit = chars.clone().next().and_then(|(_, d)| d.to_digit(16));
                            let Some(digit) = digit else { break };
                            chars.next();
                            value = value * 16 + digit;
                        }
                        char::from_u32(value)?
                    }
                    other => other,
                });
            }
            c => out.push(c),
        }
    }
    None
}

#[derive(Debug, Clone)]
struct ScopedName {
    absolute: bool,
    parts: Vec<String>,
}

impl std::fmt::Display for ScopedName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.absolute {
            write!(f, "::")?;
        }
        write!(f, "{}", self.parts.join("::"))
    }
}

#[derive(Debug, Clone)]
enum TypeSpec {
    Primitive(Primitive),
    Sequence(Box<TypeSpec>),
    Named(ScopedName),
}

#[derive(Debug, Clone)]
enum Expr {
    Int(i128),
    Float(f64),
    Str(String),
    Bool(bool),
    Name(ScopedName),
    Unary(&'static str, Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone)]
struct Annotation {
    name: String,
    args: Vec<Token>,
    line: usize,
}

#[derive(Debug, Clone)]
struct Declarator {
    name: String,
    dims: Vec<Expr>,
}

#[derive(Debug, Clone)]
struct AstMember {
    ty: TypeSpec,
    declarator: Declarator,
    annotations: Vec<Annotation>,
    line: usize,
}

#[derive(Debug, Clone)]
struct AstCase {
    labels: Vec<Expr>,
    default: bool,
    member: AstMember,
}

#[derive(Debug, Clone)]
enum DeclKind {
    Struct {
        base: Option<ScopedName>,
        members: Vec<AstMember>,
    },
    Union {
        switch: TypeSpec,
        cases: Vec<AstCase>,
    },
    Enum {
        enumerators: Vec<(String, Vec<Annotation>)>,
    },
    Typedef {
        ty: TypeSpec,
        dims: Vec<Expr>,
    },
    Const {
        ty: TypeSpec,
        value: Expr,
    },
}

#[derive(Debug, Clone)]
struct Decl {
    scope: Vec<String>,
    name: String,
    annotations: Vec<Annotation>,
    kind: DeclKind,
    line: usize,
}

impl Decl {
    fn full_name(&self) -> String {
        let mut parts = self.scope.clone();
        parts.push(self.name.clone());
        parts.join("::")
    }
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    scope: Vec<String>,
    decls: Vec<Decl>,
    /// Inside `<...>`, where `>>` closes two rather than shifting.
    in_angle: bool,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos).map(|t| &t.tok)
    }

    fn line(&self) -> usize {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .map_or(1, |t| t.line)
    }

    fn next(&mut self) -> Result<Tok, DecodeError> {
        let token = self
            .tokens
            .get(self.pos)
            .ok_or_else(|| error(self.line(), "the definition ends too soon"))?;
        self.pos += 1;
        Ok(token.tok.clone())
    }

    fn at_punct(&self, punct: &str) -> bool {
        matches!(self.peek(), Some(Tok::Punct(p)) if *p == punct)
    }

    fn at_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(w)) if w == word)
    }

    fn eat_punct(&mut self, punct: &str) -> bool {
        let at = self.at_punct(punct);
        if at {
            self.pos += 1;
        }
        at
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let at = self.at_word(word);
        if at {
            self.pos += 1;
        }
        at
    }

    fn expect(&mut self, punct: &str) -> Result<(), DecodeError> {
        let line = self.line();
        match self.next()? {
            Tok::Punct(p) if p == punct => Ok(()),
            other => Err(error(line, format!("expected `{punct}`, found `{other}`"))),
        }
    }

    /// Expects a `>`, splitting a `>>` that closes two at once.
    fn close_angle(&mut self) -> Result<(), DecodeError> {
        if self.at_punct(">>") {
            if let Some(token) = self.tokens.get_mut(self.pos) {
                token.tok = Tok::Punct(">");
            }
            return Ok(());
        }
        self.expect(">")
    }

    fn ident(&mut self) -> Result<String, DecodeError> {
        let line = self.line();
        match self.next()? {
            Tok::Ident(name) => Ok(name),
            other => Err(error(line, format!("expected a name, found `{other}`"))),
        }
    }

    fn scoped_name(&mut self) -> Result<ScopedName, DecodeError> {
        let absolute = self.eat_punct("::");
        let mut parts = vec![self.ident()?];
        while self.eat_punct("::") {
            parts.push(self.ident()?);
        }
        Ok(ScopedName { absolute, parts })
    }

    fn annotations(&mut self) -> Result<Vec<Annotation>, DecodeError> {
        let mut annotations = Vec::new();
        while self.at_punct("@") {
            let line = self.line();
            self.pos += 1;
            let name = self.scoped_name()?.parts.pop().unwrap_or_default();
            let mut args = Vec::new();
            if self.eat_punct("(") {
                let mut depth = 1;
                loop {
                    let token = self
                        .tokens
                        .get(self.pos)
                        .cloned()
                        .ok_or_else(|| error(line, format!("`@{name}(` is never closed")))?;
                    self.pos += 1;
                    match token.tok {
                        Tok::Punct("(") => depth += 1,
                        Tok::Punct(")") => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    args.push(token);
                }
            }
            annotations.push(Annotation { name, args, line });
        }
        Ok(annotations)
    }

    fn skip_braces(&mut self) -> Result<(), DecodeError> {
        self.expect("{")?;
        let mut depth = 1;
        while depth > 0 {
            match self.next()? {
                Tok::Punct("{") => depth += 1,
                Tok::Punct("}") => depth -= 1,
                _ => {}
            }
        }
        Ok(())
    }

    fn definitions(&mut self) -> Result<(), DecodeError> {
        while self.peek().is_some() && !self.at_punct("}") {
            self.definition()?;
        }
        Ok(())
    }

    fn definition(&mut self) -> Result<(), DecodeError> {
        // A declaration of an annotation, `@annotation name { ... };`, declares nothing
        // a message holds.
        if self.at_punct("@")
            && matches!(self.tokens.get(self.pos + 1).map(|t| &t.tok), Some(Tok::Ident(w)) if w == "annotation")
        {
            self.pos += 2;
            self.ident()?;
            self.skip_braces()?;
            return self.expect(";");
        }
        let annotations = self.annotations()?;
        let line = self.line();
        let keyword = self.ident()?;
        match keyword.as_str() {
            "module" => {
                let name = self.ident()?;
                self.expect("{")?;
                self.scope.push(name);
                self.definitions()?;
                self.scope.pop();
                self.expect("}")?;
            }
            "struct" => {
                let name = self.ident()?;
                if !self.at_punct(";") {
                    let base = if self.eat_punct(":") {
                        Some(self.scoped_name()?)
                    } else {
                        None
                    };
                    self.expect("{")?;
                    let mut members = Vec::new();
                    while !self.eat_punct("}") {
                        members.extend(self.members()?);
                    }
                    self.declare(name, annotations, DeclKind::Struct { base, members }, line);
                }
            }
            "union" => {
                let name = self.ident()?;
                if !self.at_punct(";") {
                    self.union(name, annotations, line)?;
                }
            }
            "enum" => {
                let name = self.ident()?;
                self.expect("{")?;
                let mut enumerators = Vec::new();
                while !self.eat_punct("}") {
                    let annotations = self.annotations()?;
                    enumerators.push((self.ident()?, annotations));
                    if !self.eat_punct(",") {
                        self.expect("}")?;
                        break;
                    }
                }
                self.declare(name, annotations, DeclKind::Enum { enumerators }, line);
            }
            "typedef" => {
                let ty = self.type_spec()?;
                loop {
                    let declarator = self.declarator()?;
                    self.declare(
                        declarator.name,
                        annotations.clone(),
                        DeclKind::Typedef {
                            ty: ty.clone(),
                            dims: declarator.dims,
                        },
                        line,
                    );
                    if !self.eat_punct(",") {
                        break;
                    }
                }
            }
            "const" => {
                let ty = self.type_spec()?;
                let name = self.ident()?;
                self.expect("=")?;
                let value = self.expr()?;
                self.declare(name, annotations, DeclKind::Const { ty, value }, line);
            }
            other => {
                return Err(error(
                    line,
                    format!("`{other}` declarations cannot be read yet"),
                ));
            }
        }
        self.expect(";")
    }

    fn declare(&mut self, name: String, annotations: Vec<Annotation>, kind: DeclKind, line: usize) {
        self.decls.push(Decl {
            scope: self.scope.clone(),
            name,
            annotations,
            kind,
            line,
        });
    }

    fn union(
        &mut self,
        name: String,
        annotations: Vec<Annotation>,
        line: usize,
    ) -> Result<(), DecodeError> {
        if !self.eat_word("switch") {
            return Err(error(line, format!("union `{name}` has no `switch`")));
        }
        self.expect("(")?;
        self.annotations()?;
        let switch = self.type_spec()?;
        self.expect(")")?;
        self.expect("{")?;
        let mut cases = Vec::new();
        while !self.eat_punct("}") {
            let mut labels = Vec::new();
            let mut default = false;
            loop {
                if self.eat_word("case") {
                    labels.push(self.expr()?);
                    self.expect(":")?;
                } else if self.eat_word("default") {
                    default = true;
                    self.expect(":")?;
                } else {
                    break;
                }
            }
            if labels.is_empty() && !default {
                return Err(error(
                    self.line(),
                    format!("union `{name}` has a member with no `case`"),
                ));
            }
            let annotations = self.annotations()?;
            let member_line = self.line();
            let ty = self.type_spec()?;
            let declarator = self.declarator()?;
            self.expect(";")?;
            cases.push(AstCase {
                labels,
                default,
                member: AstMember {
                    ty,
                    declarator,
                    annotations,
                    line: member_line,
                },
            });
        }
        self.declare(name, annotations, DeclKind::Union { switch, cases }, line);
        Ok(())
    }

    fn members(&mut self) -> Result<Vec<AstMember>, DecodeError> {
        let annotations = self.annotations()?;
        let line = self.line();
        let ty = self.type_spec()?;
        let mut members = Vec::new();
        loop {
            members.push(AstMember {
                ty: ty.clone(),
                declarator: self.declarator()?,
                annotations: annotations.clone(),
                line,
            });
            if !self.eat_punct(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(members)
    }

    fn declarator(&mut self) -> Result<Declarator, DecodeError> {
        let name = self.ident()?;
        let mut dims = Vec::new();
        while self.eat_punct("[") {
            dims.push(self.expr()?);
            self.expect("]")?;
        }
        Ok(Declarator { name, dims })
    }

    fn type_spec(&mut self) -> Result<TypeSpec, DecodeError> {
        let line = self.line();
        let Some(Tok::Ident(word)) = self.peek().cloned() else {
            return Err(error(line, "expected a type"));
        };
        let primitive = |p| Ok(TypeSpec::Primitive(p));
        match word.as_str() {
            "sequence" => {
                self.pos += 1;
                self.expect("<")?;
                let outer = std::mem::replace(&mut self.in_angle, true);
                let inner = self.type_spec()?;
                if self.eat_punct(",") {
                    self.expr()?;
                }
                self.close_angle()?;
                self.in_angle = outer;
                Ok(TypeSpec::Sequence(Box::new(inner)))
            }
            "string" | "wstring" => {
                self.pos += 1;
                if self.eat_punct("<") {
                    let outer = std::mem::replace(&mut self.in_angle, true);
                    self.expr()?;
                    self.close_angle()?;
                    self.in_angle = outer;
                }
                primitive(if word == "string" {
                    Primitive::String
                } else {
                    Primitive::WString
                })
            }
            "unsigned" => {
                self.pos += 1;
                if self.eat_word("short") {
                    primitive(Primitive::UInt16)
                } else if self.eat_word("long") {
                    if self.eat_word("long") {
                        primitive(Primitive::UInt64)
                    } else {
                        primitive(Primitive::UInt32)
                    }
                } else {
                    Err(error(line, "`unsigned` what?"))
                }
            }
            "long" => {
                self.pos += 1;
                if self.eat_word("long") {
                    primitive(Primitive::Int64)
                } else if self.at_word("double") {
                    Err(error(line, "`long double` cannot be read yet"))
                } else {
                    primitive(Primitive::Int32)
                }
            }
            "fixed" | "any" | "map" | "Object" | "ValueBase" => {
                Err(error(line, format!("`{word}` cannot be read yet")))
            }
            _ => match idl_primitive(&word) {
                Some(p) => {
                    self.pos += 1;
                    primitive(p)
                }
                None => Ok(TypeSpec::Named(self.scoped_name()?)),
            },
        }
    }

    fn expr(&mut self) -> Result<Expr, DecodeError> {
        self.binary(0)
    }

    fn binary(&mut self, level: usize) -> Result<Expr, DecodeError> {
        const LEVELS: [&[&str]; 6] = [
            &["|"],
            &["^"],
            &["&"],
            &["<<", ">>"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        let Some(ops) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        loop {
            let op = match self.peek() {
                Some(Tok::Punct(p)) if ops.contains(p) && !(self.in_angle && *p == ">>") => *p,
                _ => break,
            };
            self.pos += 1;
            let right = self.binary(level + 1)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, DecodeError> {
        for op in ["-", "+", "~"] {
            if self.eat_punct(op) {
                return Ok(Expr::Unary(op, Box::new(self.unary()?)));
            }
        }
        let line = self.line();
        match self.peek().cloned() {
            Some(Tok::Punct("(")) => {
                self.pos += 1;
                let outer = std::mem::replace(&mut self.in_angle, false);
                let inner = self.expr()?;
                self.in_angle = outer;
                self.expect(")")?;
                Ok(inner)
            }
            Some(Tok::Int(i)) => {
                self.pos += 1;
                Ok(Expr::Int(i))
            }
            Some(Tok::Char(c)) => {
                self.pos += 1;
                Ok(Expr::Int(i128::from(c)))
            }
            Some(Tok::Float(x)) => {
                self.pos += 1;
                Ok(Expr::Float(x))
            }
            Some(Tok::Str(s)) => {
                self.pos += 1;
                Ok(Expr::Str(s))
            }
            Some(Tok::Ident(word)) if word == "TRUE" || word == "FALSE" => {
                self.pos += 1;
                Ok(Expr::Bool(word == "TRUE"))
            }
            Some(Tok::Ident(_) | Tok::Punct("::")) => Ok(Expr::Name(self.scoped_name()?)),
            Some(other) => Err(error(line, format!("expected a value, found `{other}`"))),
            None => Err(error(line, "expected a value")),
        }
    }
}

fn idl_primitive(word: &str) -> Option<Primitive> {
    Some(match word {
        "boolean" => Primitive::Bool,
        // A `char` is a byte, as Foxglove reads it; `wchar` is as wide as a writer chose.
        "char" | "octet" | "uint8" => Primitive::UInt8,
        "wchar" => Primitive::WString,
        "int8" => Primitive::Int8,
        "short" | "int16" => Primitive::Int16,
        "uint16" => Primitive::UInt16,
        "int32" => Primitive::Int32,
        "uint32" => Primitive::UInt32,
        "int64" => Primitive::Int64,
        "uint64" => Primitive::UInt64,
        "float" => Primitive::Float32,
        "double" => Primitive::Float64,
        _ => return None,
    })
}

/// A primitive's name, as ROS message definitions write it.
fn primitive_name(p: Primitive) -> &'static str {
    match p {
        Primitive::Bool => "bool",
        Primitive::Int8 => "int8",
        Primitive::UInt8 => "uint8",
        Primitive::Int16 => "int16",
        Primitive::UInt16 => "uint16",
        Primitive::Int32 => "int32",
        Primitive::UInt32 => "uint32",
        Primitive::Int64 => "int64",
        Primitive::UInt64 => "uint64",
        Primitive::Float32 => "float32",
        Primitive::Float64 => "float64",
        Primitive::String => "string",
        Primitive::WString => "wstring",
        Primitive::Time => "time",
        Primitive::Duration => "duration",
    }
}

#[derive(Debug, Clone)]
enum ConstValue {
    Int(i128),
    Float(f64),
    Str(String),
    Bool(bool),
}

impl std::fmt::Display for ConstValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConstValue::Int(i) => write!(f, "{i}"),
            ConstValue::Float(x) => write!(f, "{x}"),
            ConstValue::Str(s) => write!(f, "{s}"),
            ConstValue::Bool(b) => write!(f, "{b}"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Named {
    /// A struct, union or enum: its index among the schema's types.
    Type(usize),
    Typedef(usize),
    Const(usize),
    /// An enumerator: its enum's declaration and its place in it.
    Enumerator(usize, usize),
}

struct Resolver<'d> {
    decls: &'d [Decl],
    ros2: bool,
    names: HashMap<String, Named>,
    /// The declaration of each type, in the order of [`Schema::types`].
    type_decls: Vec<usize>,
}

impl<'d> Resolver<'d> {
    fn new(decls: &'d [Decl], ros2: bool) -> Result<Self, DecodeError> {
        let mut names = HashMap::new();
        let mut type_decls = Vec::new();
        for (index, decl) in decls.iter().enumerate() {
            let named = match &decl.kind {
                DeclKind::Struct { .. } | DeclKind::Union { .. } | DeclKind::Enum { .. } => {
                    type_decls.push(index);
                    Named::Type(type_decls.len() - 1)
                }
                DeclKind::Typedef { .. } => Named::Typedef(index),
                DeclKind::Const { .. } => Named::Const(index),
            };
            if names.insert(decl.full_name(), named).is_some() {
                return Err(error(
                    decl.line,
                    format!("`{}` is declared twice", decl.full_name()),
                ));
            }
            // An enumerator is named both within its enum and beside it.
            if let DeclKind::Enum { enumerators } = &decl.kind {
                for (place, (name, _)) in enumerators.iter().enumerate() {
                    let mut within = decl.scope.clone();
                    within.push(decl.name.clone());
                    within.push(name.clone());
                    names.insert(within.join("::"), Named::Enumerator(index, place));
                    let mut beside = decl.scope.clone();
                    beside.push(name.clone());
                    names
                        .entry(beside.join("::"))
                        .or_insert(Named::Enumerator(index, place));
                }
            }
        }
        Ok(Self {
            decls,
            ros2,
            names,
            type_decls,
        })
    }

    fn lookup(&self, scope: &[String], name: &ScopedName) -> Option<Named> {
        let joined = name.parts.join("::");
        if name.absolute {
            return self.names.get(&joined).copied();
        }
        (0..=scope.len()).rev().find_map(|depth| {
            let key = if depth == 0 {
                joined.clone()
            } else {
                format!("{}::{joined}", scope[..depth].join("::"))
            };
            self.names.get(&key).copied()
        })
    }

    fn schema(&self, root: &str) -> Result<Schema, DecodeError> {
        let root_name = ScopedName {
            absolute: true,
            parts: root
                .replace('/', "::")
                .split("::")
                .filter(|p| !p.is_empty())
                .map(str::to_string)
                .collect(),
        };
        let mut found = self.lookup(&[], &root_name);
        // `pkg/Type` names `pkg/msg/Type`, as in ROS 2's own tools.
        if found.is_none() && self.ros2 && root_name.parts.len() == 2 {
            let mut with_msg = root_name.clone();
            with_msg.parts.insert(1, "msg".into());
            found = self.lookup(&[], &with_msg);
        }
        let root_index = match found {
            Some(Named::Type(index))
                if !matches!(
                    self.decls[self.type_decls[index]].kind,
                    DeclKind::Enum { .. }
                ) =>
            {
                index
            }
            _ => {
                return Err(error(
                    1,
                    format!("`{root}` is not a struct or union this definition declares"),
                ));
            }
        };
        let types = self
            .type_decls
            .iter()
            .map(|&index| self.aggregate(&self.decls[index]))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Schema::rooted(types, root_index))
    }

    /// A type's name as callers see it: `a::b::Type`, or `pkg/Type` for ROS 2.
    fn display_name(&self, decl: &Decl) -> String {
        let full = decl.full_name();
        if self.ros2 {
            full.replace("::", "/").replacen("/msg/", "/", 1)
        } else {
            full
        }
    }

    fn aggregate(&self, decl: &Decl) -> Result<Aggregate, DecodeError> {
        let name = self.display_name(decl);
        Ok(match &decl.kind {
            DeclKind::Struct { .. } => {
                let mut members = self.struct_members(decl, 0)?;
                if self.ros2 {
                    for member in &mut members {
                        member.name = shown_name(&name, &member.name);
                    }
                }
                let mut constants = Vec::new();
                let mut holder = decl.scope.clone();
                holder.push(format!("{}_Constants", decl.name));
                for constant in self.decls.iter().filter(|d| d.scope == holder) {
                    if let DeclKind::Const { ty, value } = &constant.kind {
                        constants.push(Constant {
                            ty: self.type_text(ty),
                            name: constant.name.clone(),
                            value: self
                                .eval(value, &constant.scope, 0, constant.line)?
                                .to_string(),
                        });
                    }
                }
                Aggregate::Struct(Struct {
                    name,
                    extensibility: self.extensibility(decl)?,
                    members,
                    one_byte_if_empty: false,
                    constants,
                })
            }
            DeclKind::Union { switch, cases } => {
                let discriminator = self.resolve(switch, &decl.scope, decl.line, 0)?;
                let switchable = match &discriminator {
                    Ty::Primitive(p) => !matches!(
                        p,
                        Primitive::Float32
                            | Primitive::Float64
                            | Primitive::String
                            | Primitive::WString
                    ),
                    Ty::Named(index) => matches!(
                        self.decls[self.type_decls[*index]].kind,
                        DeclKind::Enum { .. }
                    ),
                    _ => false,
                };
                if !switchable {
                    return Err(error(
                        decl.line,
                        format!("union `{name}` cannot switch on that type"),
                    ));
                }
                let cases = cases
                    .iter()
                    .zip(0..)
                    .map(|(case, id)| {
                        let labels = case
                            .labels
                            .iter()
                            .map(|label| self.integer(label, &decl.scope, case.member.line, 0))
                            .collect::<Result<Vec<_>, _>>()?;
                        Ok(Case {
                            labels,
                            default: case.default,
                            member: self.member(&case.member, &decl.scope, id)?,
                        })
                    })
                    .collect::<Result<Vec<_>, DecodeError>>()?;
                Aggregate::Union(Union {
                    name,
                    extensibility: self.extensibility(decl)?,
                    discriminator,
                    cases,
                })
            }
            DeclKind::Enum { enumerators } => {
                let size =
                    match self.annotation_int(&decl.annotations, "bit_bound", &decl.scope, 0)? {
                        Some(bits) if bits <= 8 => 1,
                        Some(bits) if bits <= 16 => 2,
                        _ => 4,
                    };
                let enumerators = (0..enumerators.len())
                    .map(|place| {
                        Ok((
                            enumerators[place].0.clone(),
                            self.enumerator(decl, place, 0)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, DecodeError>>()?;
                Aggregate::Enum(Enum {
                    name,
                    size,
                    enumerators,
                })
            }
            DeclKind::Typedef { .. } | DeclKind::Const { .. } => {
                return Err(error(decl.line, "not a type"));
            }
        })
    }

    /// An enumerator's value: its `@value`, or one more than the one before it.
    fn enumerator(&self, decl: &Decl, place: usize, depth: usize) -> Result<i64, DecodeError> {
        let DeclKind::Enum { enumerators } = &decl.kind else {
            return Err(error(decl.line, "not an enum"));
        };
        if depth > DEEPEST {
            return Err(error(
                decl.line,
                "enumerators refer to each other too deeply",
            ));
        }
        let mut value = -1i64;
        for (_, annotations) in enumerators.iter().take(place + 1) {
            value = match self.annotation_int(annotations, "value", &decl.scope, depth + 1)? {
                Some(explicit) => explicit,
                None => value.saturating_add(1),
            };
        }
        Ok(value)
    }

    fn extensibility(&self, decl: &Decl) -> Result<Extensibility, DecodeError> {
        let mut extensibility = Extensibility::Final;
        for annotation in &decl.annotations {
            let named = |kind: &str| match kind.to_ascii_uppercase().as_str() {
                "FINAL" => Some(Extensibility::Final),
                "APPENDABLE" => Some(Extensibility::Appendable),
                "MUTABLE" => Some(Extensibility::Mutable),
                _ => None,
            };
            match annotation.name.as_str() {
                "final" | "appendable" | "mutable" => {
                    extensibility = named(&annotation.name).unwrap_or(extensibility);
                }
                "extensibility" => {
                    let kind = match annotation.args.first().map(|t| &t.tok) {
                        Some(Tok::Ident(kind)) => named(kind),
                        _ => None,
                    };
                    extensibility = kind.ok_or_else(|| {
                        error(
                            annotation.line,
                            "`@extensibility` takes FINAL, APPENDABLE or MUTABLE",
                        )
                    })?;
                }
                "autoid" => {
                    let sequential = matches!(
                        annotation.args.first().map(|t| &t.tok),
                        Some(Tok::Ident(kind)) if kind == "SEQUENTIAL"
                    );
                    if !sequential {
                        return Err(DecodeError::Unreadable(format!(
                            "`{}`'s member ids made by hashing their names (`@autoid(HASH)`)",
                            decl.full_name()
                        )));
                    }
                }
                _ => {}
            }
        }
        Ok(extensibility)
    }

    fn struct_members(&self, decl: &Decl, depth: usize) -> Result<Vec<Member>, DecodeError> {
        let DeclKind::Struct { base, members } = &decl.kind else {
            return Err(error(
                decl.line,
                format!("`{}` is not a struct", decl.full_name()),
            ));
        };
        if depth > DEEPEST {
            return Err(error(
                decl.line,
                "structs inherit from each other too deeply",
            ));
        }
        let mut out = match base {
            Some(base) => match self.lookup(&decl.scope, base) {
                Some(Named::Type(index)) => {
                    self.struct_members(&self.decls[self.type_decls[index]], depth + 1)?
                }
                _ => return Err(error(decl.line, format!("base `{base}` is not a struct"))),
            },
            None => Vec::new(),
        };
        let mut next_id = out.last().map_or(0, |m: &Member| m.id.saturating_add(1));
        for member in members {
            let resolved = self.member(member, &decl.scope, next_id)?;
            next_id = resolved.id.saturating_add(1);
            out.push(resolved);
        }
        Ok(out)
    }

    fn member(
        &self,
        member: &AstMember,
        scope: &[String],
        next_id: u32,
    ) -> Result<Member, DecodeError> {
        let mut ty = self.resolve(&member.ty, scope, member.line, 0)?;
        if !member.declarator.dims.is_empty() {
            let dims = self.dims(&member.declarator.dims, scope, member.line)?;
            ty = array(ty, dims);
        }
        let id = match self.annotation_int(&member.annotations, "id", scope, 0)? {
            Some(id) => {
                u32::try_from(id).map_err(|_| error(member.line, "an `@id` must fit in 28 bits"))?
            }
            None => next_id,
        };
        let optional = member.annotations.iter().any(|a| {
            a.name == "optional"
                && !matches!(a.args.first().map(|t| &t.tok), Some(Tok::Ident(v)) if v == "FALSE")
        });
        let default = member
            .annotations
            .iter()
            .find(|a| a.name == "default")
            .and_then(|annotation| self.default_value(annotation, &ty, scope));
        Ok(Member {
            name: Arc::from(member.declarator.name.as_str()),
            ty,
            id,
            optional,
            default,
        })
    }

    /// A member's `@default(…)` or `@default(value=…)`, for a member of primitives or enums,
    /// as Foxglove keeps it: `buildFieldDeserInfo` in `@foxglove/omgidl-serialization`
    /// 1.2.5 keeps a `defaultValue` for every member that is not a struct or union, and
    /// `getFieldDefault` gives it as it is, before looking at the member's shape. So a
    /// sequence or array is given the annotation's one value, not a collection of it. It
    /// is held as the element's own kind of value where it fits, as written otherwise.
    /// One that cannot be worked out is passed over, as every other annotation that does
    /// not change the bytes is: `rosidl` writes one on every ROS 2 field with a default,
    /// and those types are final, so they never need it.
    fn default_value(&self, annotation: &Annotation, ty: &Ty, scope: &[String]) -> Option<Value> {
        let mut element = ty;
        while let Ty::Sequence(inner) | Ty::Array(inner, _) = element {
            element = inner;
        }
        let primitive = match element {
            Ty::Primitive(p) => *p,
            Ty::Named(index)
                if matches!(
                    self.decls[self.type_decls[*index]].kind,
                    DeclKind::Enum { .. }
                ) =>
            {
                Primitive::UInt32
            }
            _ => return None,
        };
        let mut tokens = annotation.args.clone();
        if let [first, second, ..] = &tokens[..]
            && first.tok == Tok::Ident("value".into())
            && second.tok == Tok::Punct("=")
        {
            tokens.drain(..2);
        }
        let mut parser = Parser {
            tokens,
            pos: 0,
            scope: Vec::new(),
            decls: Vec::new(),
            in_angle: false,
        };
        let expr = parser.expr().ok()?;
        let value = self.eval(&expr, scope, 0, annotation.line).ok()?;
        let as_written = |value: ConstValue| match value {
            ConstValue::Int(i) => i64::try_from(i)
                .map(Value::Int)
                .or_else(|_| u64::try_from(i).map(Value::UInt))
                .unwrap_or(Value::Float(i as f64)),
            ConstValue::Float(x) => Value::Float(x),
            ConstValue::Str(s) => Value::String(s),
            ConstValue::Bool(b) => Value::Bool(b),
        };
        Some(match (primitive, value) {
            (Primitive::Float32 | Primitive::Float64, ConstValue::Int(i)) => Value::Float(i as f64),
            (
                Primitive::Int8 | Primitive::Int16 | Primitive::Int32 | Primitive::Int64,
                ConstValue::Int(i),
            ) => i64::try_from(i).map_or_else(|_| as_written(ConstValue::Int(i)), Value::Int),
            (
                Primitive::UInt8 | Primitive::UInt16 | Primitive::UInt32 | Primitive::UInt64,
                ConstValue::Int(i),
            ) => u64::try_from(i).map_or_else(|_| as_written(ConstValue::Int(i)), Value::UInt),
            (_, value) => as_written(value),
        })
    }

    fn dims(
        &self,
        dims: &[Expr],
        scope: &[String],
        line: usize,
    ) -> Result<Vec<usize>, DecodeError> {
        dims.iter()
            .map(|dim| {
                let n = self.integer(dim, scope, line, 0)?;
                usize::try_from(n)
                    .map_err(|_| error(line, format!("an array cannot hold {n} elements")))
            })
            .collect()
    }

    fn resolve(
        &self,
        spec: &TypeSpec,
        scope: &[String],
        line: usize,
        depth: usize,
    ) -> Result<Ty, DecodeError> {
        if depth > DEEPEST {
            return Err(error(line, "typedefs refer to each other too deeply"));
        }
        Ok(match spec {
            TypeSpec::Primitive(p) => Ty::Primitive(*p),
            TypeSpec::Sequence(inner) => {
                Ty::Sequence(Box::new(self.resolve(inner, scope, line, depth + 1)?))
            }
            TypeSpec::Named(name) => match self.lookup(scope, name) {
                Some(Named::Type(index)) => Ty::Named(index),
                Some(Named::Typedef(index)) => {
                    let decl = &self.decls[index];
                    let DeclKind::Typedef { ty, dims } = &decl.kind else {
                        return Err(error(line, "not a typedef"));
                    };
                    let base = self.resolve(ty, &decl.scope, decl.line, depth + 1)?;
                    if dims.is_empty() {
                        base
                    } else {
                        array(base, self.dims(dims, &decl.scope, decl.line)?)
                    }
                }
                Some(Named::Const(_) | Named::Enumerator(..)) => {
                    return Err(error(line, format!("`{name}` is a constant, not a type")));
                }
                None => return Err(error(line, format!("`{name}` is not declared"))),
            },
        })
    }

    /// A type as constants show it: a primitive's ROS name, or a type's own name.
    fn type_text(&self, spec: &TypeSpec) -> String {
        match spec {
            TypeSpec::Primitive(p) => primitive_name(*p).to_string(),
            TypeSpec::Sequence(inner) => format!("sequence<{}>", self.type_text(inner)),
            TypeSpec::Named(name) => name.to_string(),
        }
    }

    fn annotation_int(
        &self,
        annotations: &[Annotation],
        name: &str,
        scope: &[String],
        depth: usize,
    ) -> Result<Option<i64>, DecodeError> {
        let Some(annotation) = annotations.iter().find(|a| a.name == name) else {
            return Ok(None);
        };
        let mut parser = Parser {
            tokens: annotation.args.clone(),
            pos: 0,
            scope: Vec::new(),
            decls: Vec::new(),
            in_angle: false,
        };
        let expr = parser.expr()?;
        Ok(Some(self.integer(&expr, scope, annotation.line, depth)?))
    }

    fn integer(
        &self,
        expr: &Expr,
        scope: &[String],
        line: usize,
        depth: usize,
    ) -> Result<i64, DecodeError> {
        match self.eval(expr, scope, depth, line)? {
            ConstValue::Int(i) => {
                i64::try_from(i).map_err(|_| error(line, format!("{i} is too large")))
            }
            ConstValue::Bool(b) => Ok(i64::from(b)),
            other => Err(error(
                line,
                format!("expected a whole number, found {other}"),
            )),
        }
    }

    fn eval(
        &self,
        expr: &Expr,
        scope: &[String],
        depth: usize,
        line: usize,
    ) -> Result<ConstValue, DecodeError> {
        if depth > DEEPEST {
            return Err(error(line, "constants refer to each other too deeply"));
        }
        Ok(match expr {
            Expr::Int(i) => ConstValue::Int(*i),
            Expr::Float(x) => ConstValue::Float(*x),
            Expr::Str(s) => ConstValue::Str(s.clone()),
            Expr::Bool(b) => ConstValue::Bool(*b),
            Expr::Name(name) => match self.lookup(scope, name) {
                Some(Named::Const(index)) => {
                    let decl = &self.decls[index];
                    let DeclKind::Const { value, .. } = &decl.kind else {
                        return Err(error(line, "not a constant"));
                    };
                    self.eval(value, &decl.scope, depth + 1, decl.line)?
                }
                Some(Named::Enumerator(index, place)) => ConstValue::Int(i128::from(
                    self.enumerator(&self.decls[index], place, depth + 1)?,
                )),
                _ => return Err(error(line, format!("`{name}` is not a constant"))),
            },
            Expr::Unary(op, inner) => match (*op, self.eval(inner, scope, depth + 1, line)?) {
                ("-", ConstValue::Int(i)) => {
                    ConstValue::Int(i.checked_neg().ok_or_else(|| error(line, "overflow"))?)
                }
                ("-", ConstValue::Float(x)) => ConstValue::Float(-x),
                ("+", value) => value,
                ("~", ConstValue::Int(i)) => ConstValue::Int(!i),
                (op, value) => return Err(error(line, format!("`{op}` cannot apply to {value}"))),
            },
            Expr::Binary(op, left, right) => {
                let left = self.eval(left, scope, depth + 1, line)?;
                let right = self.eval(right, scope, depth + 1, line)?;
                match (left, right) {
                    (ConstValue::Int(a), ConstValue::Int(b)) => {
                        let value = match *op {
                            "+" => a.checked_add(b),
                            "-" => a.checked_sub(b),
                            "*" => a.checked_mul(b),
                            "/" => a.checked_div(b),
                            "%" => a.checked_rem(b),
                            "<<" => u32::try_from(b).ok().and_then(|b| a.checked_shl(b)),
                            ">>" => u32::try_from(b).ok().and_then(|b| a.checked_shr(b)),
                            "&" => Some(a & b),
                            "|" => Some(a | b),
                            "^" => Some(a ^ b),
                            _ => None,
                        };
                        ConstValue::Int(value.ok_or_else(|| {
                            error(line, format!("{a} {op} {b} cannot be worked out"))
                        })?)
                    }
                    (a, b) => {
                        let as_float = |c: &ConstValue| match c {
                            ConstValue::Int(i) => Some(*i as f64),
                            ConstValue::Float(x) => Some(*x),
                            _ => None,
                        };
                        match (as_float(&a), as_float(&b), *op) {
                            (Some(x), Some(y), "+") => ConstValue::Float(x + y),
                            (Some(x), Some(y), "-") => ConstValue::Float(x - y),
                            (Some(x), Some(y), "*") => ConstValue::Float(x * y),
                            (Some(x), Some(y), "/") => ConstValue::Float(x / y),
                            _ => {
                                return Err(error(
                                    line,
                                    format!("{a} {op} {b} cannot be worked out"),
                                ));
                            }
                        }
                    }
                }
            }
        })
    }
}

/// An array of `ty`, merging the dimensions of an array a typedef made.
fn array(ty: Ty, dims: Vec<usize>) -> Ty {
    match ty {
        Ty::Array(inner, more) => Ty::Array(inner, dims.into_iter().chain(more).collect()),
        other => Ty::Array(Box::new(other), dims),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Decoder;
    use crate::definition::{FieldType, Repeat};
    use crate::testing::{captured, ros2idl, whole};

    fn schema(text: &str, root: &str) -> Schema {
        parse(text, root, false).unwrap()
    }

    fn structure(schema: &Schema, index: usize) -> &Struct {
        match &schema.types[index] {
            Aggregate::Struct(s) => s,
            other => panic!("{other:?} is not a struct"),
        }
    }

    fn member_ty<'a>(schema: &'a Schema, name: &str) -> &'a Ty {
        &structure(schema, 0)
            .members
            .iter()
            .find(|m| &*m.name == name)
            .unwrap_or_else(|| panic!("no member {name}"))
            .ty
    }

    #[test]
    fn decode_should_read_real_ros2_messages_from_ros2idl_as_from_ros2msg() {
        for (folder, types) in [
            (
                "ros2/fixture_pose",
                &[
                    "geometry_msgs/PoseStamped",
                    "std_msgs/Header",
                    "builtin_interfaces/Time",
                    "geometry_msgs/Pose",
                    "geometry_msgs/Point",
                    "geometry_msgs/Quaternion",
                ][..],
            ),
            ("ros2/fixture_greeting", &["std_msgs/String"][..]),
            (
                "ros2/rosout",
                &["rcl_interfaces/Log", "builtin_interfaces/Time"][..],
            ),
            (
                "ros2/parameter_events",
                &[
                    "rcl_interfaces/ParameterEvent",
                    "builtin_interfaces/Time",
                    "rcl_interfaces/Parameter",
                    "rcl_interfaces/ParameterValue",
                ][..],
            ),
        ] {
            let (from_msg, messages) = captured(folder);
            let root = format!(
                "{}/msg/{}",
                types[0].split('/').next().unwrap(),
                &types[0][types[0].find('/').unwrap() + 1..]
            );
            let from_idl = Decoder::new("cdr", &root, "ros2idl", ros2idl(types).as_bytes())
                .unwrap_or_else(|e| panic!("{folder}: {e}"));
            for data in &messages {
                assert_eq!(whole(&from_idl, data), whole(&from_msg, data), "{folder}");
            }
        }
    }

    #[test]
    fn parse_should_name_ros2idl_types_as_ros2msg_definitions_name_them() {
        let text = ros2idl(&["std_msgs/Header", "builtin_interfaces/Time"]);

        let schema = parse(&text, "std_msgs/msg/Header", true).unwrap();

        let names: Vec<String> = schema
            .definitions()
            .types
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["std_msgs/Header", "builtin_interfaces/Time"]);
    }

    fn field_names(schema: &Schema, type_name: &str) -> Vec<String> {
        schema
            .definitions()
            .types
            .into_iter()
            .find(|t| t.name == type_name)
            .unwrap_or_else(|| panic!("no {type_name}"))
            .fields
            .iter()
            .map(|f| f.name.to_string())
            .collect()
    }

    // `@foxglove/ros2idl-parser` (parseRos2idl.ts, `parseRos2idl`) renames `nanosec` to
    // `nsec` in these two types, "compatible with the rest of Foxglove".
    #[test]
    fn parse_should_name_ros2idl_times_nanoseconds_nsec_as_foxglove_does() {
        for name in ["Time", "Duration"] {
            let text = ros2idl(&[&format!("builtin_interfaces/{name}")]);

            let schema = parse(&text, &format!("builtin_interfaces/msg/{name}"), true).unwrap();

            assert_eq!(
                field_names(&schema, &format!("builtin_interfaces/{name}")),
                ["sec", "nsec"],
                "{name}"
            );
        }
    }

    // Foxglove's OMG IDL reader (`@foxglove/omgidl-serialization`) renames nothing.
    #[test]
    fn parse_should_keep_nanosec_in_omgidl_as_foxglove_does() {
        let text = "module builtin_interfaces { module msg {
            struct Time { int32 sec; uint32 nanosec; }; }; };";

        let schema = parse(text, "builtin_interfaces::msg::Time", false).unwrap();

        assert_eq!(
            field_names(&schema, "builtin_interfaces::msg::Time"),
            ["sec", "nanosec"]
        );
    }

    #[test]
    fn parse_should_find_a_ros2_type_named_without_msg() {
        let text = ros2idl(&["std_msgs/String"]);
        assert!(parse(&text, "std_msgs/String", true).is_ok());
    }

    #[test]
    fn parse_should_give_a_type_the_constants_rosidl_writes_beside_it() {
        let text = ros2idl(&["rcl_interfaces/Log", "builtin_interfaces/Time"]);

        let definitions = parse(&text, "rcl_interfaces/msg/Log", true)
            .unwrap()
            .definitions();

        let constants: Vec<(&str, &str, &str)> = definitions.types[0]
            .constants
            .iter()
            .map(|c| (&*c.ty, &*c.name, &*c.value))
            .collect();
        assert_eq!(
            constants,
            [
                ("uint8", "DEBUG", "10"),
                ("uint8", "INFO", "20"),
                ("uint8", "WARN", "30"),
                ("uint8", "ERROR", "40"),
                ("uint8", "FATAL", "50")
            ]
        );
    }

    #[test]
    fn parse_should_join_adjacent_strings_in_a_constant() {
        let definitions = schema(
            "module S_Constants { const string GREETING = \"hello, \" \"world\"; }; struct S { long a; };",
            "S",
        )
        .definitions();
        assert_eq!(definitions.types[0].constants[0].value, "hello, world");
    }

    #[test]
    fn parse_should_resolve_a_type_used_before_it_is_declared() {
        let schema = schema(
            "module a { struct Outer { b::Inner inner; }; }; module b { struct Inner { long x; }; };",
            "a::Outer",
        );
        let Ty::Named(inner) = member_ty(&schema, "inner") else {
            panic!("{schema:?}");
        };
        assert_eq!(structure(&schema, *inner).name, "b::Inner");
    }

    #[test]
    fn parse_should_merge_a_typedef_array_into_one_array_of_every_dimension() {
        let schema = schema(
            "typedef double Row[4]; typedef sequence<long> Longs; struct M { Row rows[3]; Longs values; };",
            "M",
        );
        assert_eq!(
            *member_ty(&schema, "rows"),
            Ty::Array(Box::new(Ty::Primitive(Primitive::Float64)), vec![3, 4])
        );
        assert_eq!(
            *member_ty(&schema, "values"),
            Ty::Sequence(Box::new(Ty::Primitive(Primitive::Int32)))
        );
    }

    #[test]
    fn parse_should_work_out_constant_expressions() {
        let schema = schema(
            "module m { const long BASE = 0x2; const long N = BASE * (3 + 1) << 1; }; struct S { octet a[m::N - 1]; };",
            "S",
        );
        assert_eq!(
            *member_ty(&schema, "a"),
            Ty::Array(Box::new(Ty::Primitive(Primitive::UInt8)), vec![15])
        );
    }

    #[test]
    fn parse_should_close_nested_sequences_with_one_token() {
        let schema = schema(
            "struct S { sequence<sequence<long, 5>> a; sequence<string<8>> b; };",
            "S",
        );
        assert_eq!(
            *member_ty(&schema, "a"),
            Ty::Sequence(Box::new(Ty::Sequence(Box::new(Ty::Primitive(
                Primitive::Int32
            )))))
        );
    }

    #[test]
    fn parse_should_number_enumerators_on_from_their_value_annotations() {
        let schema = schema(
            "enum Colour { RED, @value(10) GREEN, BLUE }; struct S { Colour c; };",
            "S",
        );
        let colour = schema
            .types
            .iter()
            .find_map(|t| match t {
                Aggregate::Enum(e) => Some(e),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            colour.enumerators,
            [
                ("RED".to_string(), 0),
                ("GREEN".to_string(), 10),
                ("BLUE".to_string(), 11)
            ]
        );
    }

    #[test]
    fn parse_should_take_an_enums_size_from_its_bit_bound() {
        let schema = schema(
            "@bit_bound(8) enum Small { A, B }; struct S { Small s; };",
            "S",
        );
        assert!(
            schema
                .types
                .iter()
                .any(|t| matches!(t, Aggregate::Enum(Enum { size: 1, .. })))
        );
    }

    #[test]
    fn parse_should_number_members_on_from_an_explicit_id() {
        let schema = schema(
            "@mutable struct S { long a; @id(10) long b; long c; };",
            "S",
        );
        let ids: Vec<u32> = structure(&schema, 0).members.iter().map(|m| m.id).collect();
        assert_eq!(ids, [0, 10, 11]);
    }

    #[test]
    fn parse_should_read_extensibility_from_either_annotation() {
        let schema = schema(
            "@appendable struct A { long x; }; @extensibility(MUTABLE) struct B { A a; }; struct C { B b; };",
            "C",
        );
        let kinds: Vec<(String, Extensibility)> = schema
            .types
            .iter()
            .map(|t| match t {
                Aggregate::Struct(s) => (s.name.clone(), s.extensibility),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                ("C".to_string(), Extensibility::Final),
                ("B".to_string(), Extensibility::Mutable),
                ("A".to_string(), Extensibility::Appendable),
            ]
        );
    }

    #[test]
    fn parse_should_refuse_member_ids_made_by_hashing_names() {
        let error = parse("@mutable @autoid(HASH) struct S { long a; };", "S", false).unwrap_err();
        assert!(matches!(error, DecodeError::Unreadable(_)), "{error:?}");
        assert!(
            parse(
                "@mutable @autoid(SEQUENTIAL) struct S { long a; };",
                "S",
                false
            )
            .is_ok()
        );
    }

    #[test]
    fn parse_should_mark_optional_members() {
        let schema = schema(
            "struct S { @optional long a; @optional(FALSE) long b; long c; };",
            "S",
        );
        let optional: Vec<bool> = structure(&schema, 0)
            .members
            .iter()
            .map(|m| m.optional)
            .collect();
        assert_eq!(optional, [true, false, false]);
    }

    #[test]
    fn parse_should_read_a_union_with_cases_named_by_enumerators() {
        let schema = schema(
            "enum Kind { NUMBER, TEXT, NOTHING };
             union Either switch (Kind) { case NUMBER: double number; case Kind::TEXT: string text; default: octet other; };
             struct S { Either value; };",
            "S",
        );
        let either = schema
            .types
            .iter()
            .find_map(|t| match t {
                Aggregate::Union(u) => Some(u),
                _ => None,
            })
            .unwrap();
        let cases: Vec<(&str, &[i64], bool)> = either
            .cases
            .iter()
            .map(|c| (&*c.member.name, &c.labels[..], c.default))
            .collect();
        assert_eq!(
            cases,
            [
                ("number", &[0][..], false),
                ("text", &[1][..], false),
                ("other", &[][..], true)
            ]
        );
    }

    #[test]
    fn parse_should_put_a_base_structs_members_first() {
        let schema = schema(
            "struct Base { long a; }; struct Derived : Base { long b; };",
            "Derived",
        );
        let names: Vec<&str> = structure(&schema, 0)
            .members
            .iter()
            .map(|m| &*m.name)
            .collect();
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn parse_should_say_on_which_line_a_type_is_not_declared() {
        let error = parse("struct S {\n  long a;\n  Missing b;\n};", "S", false).unwrap_err();
        assert!(
            matches!(&error, DecodeError::Definition { line: 3, reason } if reason.contains("Missing")),
            "{error:?}"
        );
    }

    #[test]
    fn parse_should_say_the_root_is_not_declared() {
        let error = parse("struct S { long a; };", "T", false).unwrap_err();
        assert!(
            matches!(&error, DecodeError::Definition { reason, .. } if reason.contains('T')),
            "{error:?}"
        );
    }

    #[test]
    fn definitions_should_show_an_enum_as_its_number_and_its_enumerators_as_constants() {
        let definitions = schema(
            "enum Kind { A, B }; struct S { Kind k; sequence<Kind> ks; };",
            "S",
        )
        .definitions();

        let fields: Vec<(FieldType, Repeat)> = definitions.types[0]
            .fields
            .iter()
            .map(|f| (f.ty, f.repeat))
            .collect();
        assert_eq!(
            fields,
            [
                (FieldType::Primitive(Primitive::UInt32), Repeat::Once),
                (FieldType::Primitive(Primitive::UInt32), Repeat::Sequence)
            ]
        );
        let kind = definitions.types.iter().find(|t| t.name == "Kind").unwrap();
        let constants: Vec<(&str, &str)> = kind
            .constants
            .iter()
            .map(|c| (&*c.name, &*c.value))
            .collect();
        assert_eq!(constants, [("A", "0"), ("B", "1")]);
    }

    #[test]
    fn definitions_should_show_an_array_of_several_dimensions_as_one_array() {
        let definitions = schema("struct S { float m[3][4]; };", "S").definitions();
        assert_eq!(definitions.types[0].fields[0].repeat, Repeat::Fixed(12));
    }

    /// Foxglove's own OMG IDL files, put together as a channel sends them: one text with
    /// everything the type needs (`fixtures/foxglove/omgidl/`).
    fn foxglove_idl(files: &[&str]) -> String {
        files
            .iter()
            .map(|f| {
                String::from_utf8(crate::testing::fixture(&format!("foxglove/omgidl/{f}.idl")))
                    .unwrap()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn decode_should_read_a_raw_image_the_cdr_crate_wrote_with_foxgloves_omgidl() {
        #[derive(serde::Serialize)]
        struct Time {
            sec: u32,
            nsec: u32,
        }
        #[derive(serde::Serialize)]
        struct RawImage {
            timestamp: Time,
            frame_id: String,
            width: u32,
            height: u32,
            encoding: String,
            step: u32,
            data: Vec<u8>,
        }
        let image = RawImage {
            timestamp: Time {
                sec: 1_700_000_000,
                nsec: 5,
            },
            frame_id: "camera".into(),
            width: 2,
            height: 1,
            encoding: "rgb8".into(),
            step: 6,
            data: vec![1, 2, 3, 4, 5, 255],
        };
        let data = cdr::serialize::<_, _, cdr::CdrLe>(&image, cdr::Infinite).unwrap();
        let schema = foxglove_idl(&["RawImage", "Time"]);
        let decoder =
            Decoder::new("cdr", "foxglove::RawImage", "omgidl", schema.as_bytes()).unwrap();

        let value = whole(&decoder, &data);

        assert_eq!(
            value.to_json(),
            serde_json::json!({
                "timestamp": {"sec": 1_700_000_000, "nsec": 5},
                "frame_id": "camera", "width": 2, "height": 1, "encoding": "rgb8", "step": 6,
                "data": [1, 2, 3, 4, 5, 255]
            })
        );
        assert_eq!(
            value.get("data"),
            Some(&crate::Value::Bytes(vec![1, 2, 3, 4, 5, 255]))
        );
    }

    #[test]
    fn parse_should_read_foxgloves_own_omgidl_schemas() {
        let schema = foxglove_idl(&[
            "SceneUpdate",
            "SceneEntity",
            "ArrowPrimitive",
            "Color",
            "Pose",
            "Quaternion",
            "Vector3",
            "CubePrimitive",
            "CylinderPrimitive",
            "Duration",
            "KeyValuePair",
            "LinePrimitive",
            "LineType",
            "Point3",
            "ModelPrimitive",
            "SpherePrimitive",
            "TextPrimitive",
            "Time",
            "TriangleListPrimitive",
            "SceneEntityDeletion",
            "SceneEntityDeletionType",
        ]);

        let definitions = parse(&schema, "foxglove::SceneUpdate", false)
            .unwrap()
            .definitions();

        assert_eq!(definitions.types[0].name, "foxglove::SceneUpdate");
        let line = definitions
            .types
            .iter()
            .find(|t| t.name == "foxglove::LinePrimitive")
            .unwrap();
        let names: Vec<&str> = line.fields.iter().map(|f| &*f.name).collect();
        assert_eq!(
            names,
            [
                "type",
                "pose",
                "thickness",
                "scale_invariant",
                "points",
                "color",
                "colors",
                "indices"
            ]
        );
        assert_eq!(line.fields[0].ty, FieldType::Primitive(Primitive::UInt32));
        let kinds = definitions
            .types
            .iter()
            .find(|t| t.name == "foxglove::LineType")
            .unwrap();
        let constants: Vec<(&str, &str)> = kinds
            .constants
            .iter()
            .map(|c| (&*c.name, &*c.value))
            .collect();
        assert_eq!(
            constants,
            [("LINE_STRIP", "0"), ("LINE_LOOP", "1"), ("LINE_LIST", "2")]
        );
    }
}
