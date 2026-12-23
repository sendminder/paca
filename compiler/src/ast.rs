//! Syntax nodes preserve original names and UTF-8 byte positions.
use crate::diagnostic::Span;

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Unit,
    Bool,
    I32,
    I64,
    Text,
    Bytes,
    Named(String),
    Option(Box<Type>),
    Secret(Box<Type>),
    /// Internal type for a failing call inspected by a match. Never a user binding.
    Fallible(Box<Type>, String),
}

#[derive(Debug)]
pub struct Module {
    pub package: Option<String>,
    pub functions: Vec<Function>,
    pub records: Vec<Record>,
    pub enums: Vec<Enumeration>,
    pub services: Vec<Service>,
}

#[derive(Debug)]
pub struct Function {
    pub name: Name,
    pub params: Vec<Field>,
    pub result: Type,
    pub fails: Option<Name>,
    pub body: Vec<Statement>,
}

/// Borrowing is a parameter convention, never a storable reference type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Passing {
    #[default]
    Value,
    Shared,
    Exclusive,
}

#[derive(Debug)]
pub struct Field {
    pub passing: Passing,
    pub name: Name,
    pub ty: Type,
    pub tag: Option<Name>,
}
#[derive(Debug)]
pub struct Record {
    pub name: Name,
    pub message: bool,
    pub fields: Vec<Field>,
}
#[derive(Debug)]
pub struct Enumeration {
    pub name: Name,
    pub cases: Vec<Name>,
}
#[derive(Debug)]
pub struct Service {
    pub name: Name,
    pub mappings: Vec<Mapping>,
}
#[derive(Debug)]
pub enum Mapping {
    Http {
        method: Name,
        path: Name,
        handler: Name,
    },
    Grpc {
        rpc: Name,
        handler: Name,
    },
    Error {
        variant: Variant,
        http: Option<Name>,
        grpc: Option<Name>,
    },
}

#[derive(Debug)]
pub struct Variant {
    pub owner: Name,
    pub item: Name,
}
#[derive(Debug)]
pub struct Statement {
    pub span: Span,
    pub kind: StatementKind,
}
#[derive(Debug)]
pub enum StatementKind {
    Bind {
        mutable: bool,
        name: Name,
        ty: Option<Type>,
        value: Expr,
    },
    Assign(Name, Expr),
    Call(Expr),
    Return(Expr),
    Fail(Variant),
    If(Expr, Vec<Statement>, Vec<Statement>),
    Match(Expr, Vec<Arm>),
}

#[derive(Debug)]
pub struct Arm {
    pub pattern: Pattern,
    pub body: Vec<Statement>,
    pub span: Span,
}
#[derive(Debug)]
pub enum Pattern {
    Ok(Name),
    Err(Variant),
    Some(Name),
    None,
    Variant(Variant),
}

#[derive(Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}
#[derive(Debug)]
pub enum ExprKind {
    Int(String),
    Text(String),
    Bool(bool),
    Name(Name),
    Call {
        name: Name,
        args: Vec<Expr>,
        propagate: bool,
    },
    Borrow(Passing, Box<Expr>),
    Init(Name, Vec<(Name, Expr)>),
    Variant(Variant),
    Field(Box<Expr>, Vec<Name>),
    Some(Box<Expr>),
    None,
    Group(Box<Expr>),
    Not(Box<Expr>),
    Compare(Box<Expr>, String, Box<Expr>),
    Logic {
        and: bool,
        terms: Vec<Expr>,
    },
}
