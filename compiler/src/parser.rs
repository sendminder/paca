//! Recursive descent for syntax/paca.ebnf. Lists are iterative and nesting is bounded.
use crate::{
    ast::*,
    diagnostic::{Diagnostic, Result, Span},
    lexer::{Token, decode, lex},
};

const MAX_DEPTH: usize = 48;

#[derive(Clone, Copy, PartialEq)]
enum FieldKind {
    Parameter,
    Record,
    Message,
}

fn reserved(text: &str) -> bool {
    matches!(
        text,
        "package"
            | "func"
            | "bool"
            | "i32"
            | "i64"
            | "string"
            | "bytes"
            | "Option"
            | "Secret"
            | "record"
            | "enum"
            | "return"
            | "fail"
            | "fails"
            | "let"
            | "var"
            | "try"
            | "if"
            | "else"
            | "match"
            | "case"
            | "Ok"
            | "Err"
            | "Some"
            | "None"
            | "and"
            | "or"
            | "not"
            | "true"
            | "false"
            | "message"
            | "tag"
            | "service"
            | "http"
            | "grpc"
            | "calls"
            | "on"
            | "GET"
            | "POST"
    )
}

pub fn parse(source: &str) -> Result<Module> {
    Parser {
        tokens: lex(source)?,
        at: 0,
        depth: 0,
    }
    .module()
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    at: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn current(&self) -> Token<'a> {
        self.tokens[self.at]
    }
    fn text(&self) -> &'a str {
        self.current().text
    }
    fn take(&mut self) -> Token<'a> {
        let t = self.current();
        if !t.text.is_empty() {
            self.at += 1;
        }
        t
    }
    fn error(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new("E0101", self.current().span, message)
    }
    fn span(&self, start: usize) -> Span {
        Span {
            start,
            end: self.tokens[self.at - 1].span.end,
        }
    }
    fn eat(&mut self, expected: &str) -> bool {
        if self.text() == expected {
            self.take();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, expected: &str) -> Result<()> {
        if self.eat(expected) {
            return Ok(());
        }
        if expected == "\n" {
            return Err(self.error("문장과 선언을 줄바꿈으로 구분하세요."));
        }
        Err(self.error(format!("이 위치에 '{expected}' 토큰이 필요합니다.")))
    }
    fn limit(&self) -> Diagnostic {
        Diagnostic::new(
            "E0102",
            self.current().span,
            "코드가 너무 깊게 중첩되었습니다. 식이나 함수를 나누세요.",
        )
    }
    fn nested<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.depth >= MAX_DEPTH {
            return Err(self.limit());
        }
        self.depth += 1;
        let res = f(self);
        self.depth -= 1;
        res
    }
    fn name_token(&mut self) -> Name {
        let tok = self.take();
        Name {
            text: tok.text.to_owned(),
            span: tok.span,
        }
    }
    fn name(&mut self, upper: bool) -> Result<Name> {
        let word = self.text();
        let first = word.as_bytes().first();
        if reserved(word) {
            return Err(self.error(format!(
                "'{}'은 예약어입니다. 다른 이름을 사용하세요.",
                word
            )));
        }
        let invalid = if upper {
            !first.is_some_and(u8::is_ascii_uppercase)
        } else {
            !first.is_some_and(u8::is_ascii_lowercase) || word.contains('_')
        };
        if invalid {
            return Err(self.error(if upper {
                "대문자로 시작하는 이름이 필요합니다."
            } else {
                "소문자로 시작하는 이름이 필요합니다."
            }));
        }
        if word.len() > 128 {
            return Err(Diagnostic::new(
                "E0102",
                self.current().span,
                "이름은 128자 이내로 작성하세요.",
            ));
        }
        Ok(self.name_token())
    }
    fn number(&mut self) -> Result<Name> {
        if !self
            .text()
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
        {
            return Err(self.error("십진 정수가 필요합니다."));
        }
        Ok(self.name_token())
    }
    fn list<T>(
        &mut self,
        sep: &str,
        end: &str,
        f: impl Fn(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut values = vec![f(self)?];
        while self.eat(sep) {
            if self.text() == end {
                return Err(self.error("마지막 항목 뒤에는 구분자를 쓰지 않습니다."));
            }
            values.push(f(self)?);
        }
        self.expect(end)?;
        Ok(values)
    }
    fn parens<T>(&mut self, item: impl Fn(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        self.expect("(")?;
        if self.eat(")") {
            return Ok(Vec::new());
        }
        self.list(",", ")", item)
    }
    fn module(mut self) -> Result<Module> {
        let package = if self.eat("package") {
            let mut text = self.name(false)?.text;
            while self.eat(".") {
                text.push('.');
                text.push_str(&self.name(false)?.text);
                if text.len() > 255 {
                    return Err(Diagnostic::new(
                        "E0102",
                        self.span(0),
                        "패키지 이름은 255자 이내로 작성하세요.",
                    ));
                }
            }
            self.expect("\n")?;
            Some(text)
        } else {
            None
        };
        let mut module = Module {
            package,
            functions: vec![],
            records: vec![],
            enums: vec![],
            services: vec![],
        };
        loop {
            match self.text() {
                "func" => module.functions.push(self.function()?),
                "record" | "message" => {
                    let message = self.take().text == "message";
                    let name = self.name(true)?;
                    self.expect("{")?;
                    let kind = if message {
                        FieldKind::Message
                    } else {
                        FieldKind::Record
                    };
                    let fields = self.list("\n", "}", |p| p.field(kind))?;
                    module.records.push(Record {
                        name,
                        message,
                        fields,
                    });
                }
                "enum" => {
                    self.take();
                    let name = self.name(true)?;
                    self.expect("{")?;
                    let cases = self.list("\n", "}", |p| p.name(true))?;
                    module.enums.push(Enumeration { name, cases });
                }
                "service" => {
                    self.take();
                    let name = self.name(true)?;
                    self.expect("{")?;
                    let mappings = self.list("\n", "}", Self::mapping)?;
                    module.services.push(Service { name, mappings });
                }
                _ => {
                    return Err(
                        self.error("func, record, enum, message 또는 service 선언이 필요합니다.")
                    );
                }
            }
            if self.text().is_empty() {
                return Ok(module);
            }
            self.expect("\n")?;
        }
    }
    fn mapping(&mut self) -> Result<Mapping> {
        match self.text() {
            "http" => {
                self.take();
                if !matches!(self.text(), "GET" | "POST") {
                    return Err(self.error("GET 또는 POST가 필요합니다."));
                }
                let method = self.name_token();
                if !self.text().starts_with('"') {
                    return Err(self.error("HTTP 경로 문자열이 필요합니다."));
                }
                let token = self.take();
                let path = Name {
                    text: decode(token),
                    span: token.span,
                };
                self.expect("calls")?;
                Ok(Mapping::Http {
                    method,
                    path,
                    handler: self.name(false)?,
                })
            }
            "grpc" => {
                self.take();
                let rpc = self.name(true)?;
                self.expect("calls")?;
                Ok(Mapping::Grpc {
                    rpc,
                    handler: self.name(false)?,
                })
            }
            "on" => {
                self.take();
                let variant = self.variant()?;
                let http = if self.eat("http") {
                    Some(self.number()?)
                } else {
                    None
                };
                let grpc = if self.eat("grpc") {
                    Some(self.name(true)?)
                } else {
                    None
                };
                if http.is_none() && grpc.is_none() {
                    return Err(self.error("오류에 대응하는 http 또는 grpc 상태가 필요합니다."));
                }
                Ok(Mapping::Error {
                    variant,
                    http,
                    grpc,
                })
            }
            _ => Err(self.error("http, grpc 또는 on이 필요합니다.")),
        }
    }
    fn function(&mut self) -> Result<Function> {
        self.expect("func")?;
        let name = self.name(false)?;
        let params = self.parens(|p| p.field(FieldKind::Parameter))?;
        let (result, fails) = if self.eat("->") {
            let ty = self.ty()?;
            let fails = if self.eat("fails") {
                Some(self.name(true)?)
            } else {
                None
            };
            (ty, fails)
        } else {
            (Type::Unit, None)
        };
        let body = self.block()?;
        Ok(Function {
            name,
            params,
            result,
            fails,
            body,
        })
    }
    fn ty(&mut self) -> Result<Type> {
        let ty = match self.text() {
            "bool" => Type::Bool,
            "i32" => Type::I32,
            "i64" => Type::I64,
            "string" => Type::Text,
            "bytes" => Type::Bytes,
            "Option" | "Secret" => {
                let opt = self.take().text == "Option";
                self.expect("<")?;
                let inner = Box::new(self.nested(Self::ty)?);
                self.expect(">")?;
                return Ok(if opt {
                    Type::Option(inner)
                } else {
                    Type::Secret(inner)
                });
            }
            _ => return Ok(Type::Named(self.name(true)?.text)),
        };
        self.take();
        Ok(ty)
    }
    fn passing(&mut self) -> Passing {
        if !self.eat("&") {
            Passing::Value
        } else if self.eat("var") {
            Passing::Exclusive
        } else {
            Passing::Shared
        }
    }
    fn field(&mut self, kind: FieldKind) -> Result<Field> {
        let name = self.name(false)?;
        self.expect(":")?;
        let passing = if kind == FieldKind::Parameter {
            self.passing()
        } else {
            Passing::Value
        };
        let ty = self.ty()?;
        let tag = if kind == FieldKind::Message {
            self.expect("tag")?;
            Some(self.number()?)
        } else {
            None
        };
        Ok(Field {
            name,
            ty,
            tag,
            passing,
        })
    }
    fn block(&mut self) -> Result<Vec<Statement>> {
        self.expect("{")?;
        self.nested(|p| p.list("\n", "}", Self::statement))
    }
    fn variant(&mut self) -> Result<Variant> {
        let owner = self.name(true)?;
        self.expect(".")?;
        let item = self.name(true)?;
        Ok(Variant { owner, item })
    }

    fn condition(&mut self) -> Result<Expr> {
        let keyword = self.take();
        if !self.eat("(") {
            return Err(self.error(format!("{} 뒤의 식을 소괄호로 감싸세요.", keyword.text)));
        }
        let value = self.expr()?;
        self.expect(")")?;
        Ok(value)
    }
    fn statement(&mut self) -> Result<Statement> {
        let start = self.current().span.start;
        let kind = match self.text() {
            "let" | "var" => {
                let mutable = self.take().text == "var";
                let name = self.name(false)?;
                let ty = if self.eat(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.expect("=")?;
                StatementKind::Bind {
                    mutable,
                    name,
                    ty,
                    value: self.value()?,
                }
            }
            "return" => {
                self.take();
                StatementKind::Return(self.value()?)
            }
            "fail" => {
                self.take();
                StatementKind::Fail(self.variant()?)
            }
            "if" => {
                let test = self.condition()?;
                let yes = self.block()?;
                let no = if self.eat("else") {
                    self.block()?
                } else {
                    vec![]
                };
                StatementKind::If(test, yes, no)
            }
            "match" => {
                let value = self.condition()?;
                self.expect("{")?;
                let arms = self.list("\n", "}", Self::arm)?;
                let family = |pat: &Pattern| match pat {
                    Pattern::Some(_) | Pattern::None => 0,
                    Pattern::Ok(_) | Pattern::Err(_) => 1,
                    Pattern::Variant(_) => 2,
                };
                for arm in &arms[1..] {
                    if family(&arm.pattern) != family(&arms[0].pattern) {
                        return Err(Diagnostic::new(
                            "E0101",
                            arm.span,
                            "같은 match 안에서는 같은 종류의 패턴을 사용하세요.",
                        ));
                    }
                }
                StatementKind::Match(value, arms)
            }
            _ => {
                let name = self.name(false)?;
                if self.eat("=") {
                    StatementKind::Assign(name, self.value()?)
                } else {
                    StatementKind::Call(self.call(name, false)?)
                }
            }
        };
        Ok(Statement {
            kind,
            span: self.span(start),
        })
    }
    fn arm(&mut self) -> Result<Arm> {
        let span = self.current().span;
        self.expect("case")?;
        let pattern = match self.text() {
            "Ok" | "Some" => {
                let ok = self.take().text == "Ok";
                self.expect("(")?;
                let capture = if self.text() == "_" {
                    self.name_token()
                } else {
                    self.name(false)?
                };
                self.expect(")")?;
                if ok {
                    Pattern::Ok(capture)
                } else {
                    Pattern::Some(capture)
                }
            }
            "Err" => {
                self.take();
                self.expect("(")?;
                let v = self.variant()?;
                self.expect(")")?;
                Pattern::Err(v)
            }
            "None" => {
                self.take();
                Pattern::None
            }
            _ => Pattern::Variant(self.variant()?),
        };
        Ok(Arm {
            pattern,
            span,
            body: self.block()?,
        })
    }
    fn value(&mut self) -> Result<Expr> {
        if self.eat("try") {
            let name = self.name(false)?;
            self.call(name, true)
        } else {
            self.expr()
        }
    }
    fn call(&mut self, name: Name, propagate: bool) -> Result<Expr> {
        let start = name.span.start;
        let args = self.parens(Self::argument)?;
        Ok(Expr {
            kind: ExprKind::Call {
                name,
                args,
                propagate,
            },
            span: self.span(start),
        })
    }
    fn argument(&mut self) -> Result<Expr> {
        let start = self.current().span.start;
        let passing = self.passing();
        if passing == Passing::Value {
            return self.expr();
        }
        let name = self.name(false)?;
        let place = self.project(Expr {
            span: name.span,
            kind: ExprKind::Name(name),
        })?;
        Ok(Expr {
            kind: ExprKind::Borrow(passing, Box::new(place)),
            span: self.span(start),
        })
    }
    fn project(&mut self, base: Expr) -> Result<Expr> {
        if self.text() != "." {
            return Ok(base);
        }
        let mut fields = Vec::new();
        while self.eat(".") {
            if fields.len() >= MAX_DEPTH {
                return Err(self.limit());
            }
            fields.push(self.name(false)?);
        }
        Ok(Expr {
            span: self.span(base.span.start),
            kind: ExprKind::Field(Box::new(base), fields),
        })
    }
    fn expr(&mut self) -> Result<Expr> {
        let first = self.test()?;
        let op = self.text();
        if !matches!(op, "and" | "or") {
            return Ok(first);
        }
        let start = first.span.start;
        let mut terms = vec![first];
        while self.eat(op) {
            if terms.len() >= 256 {
                return Err(self.limit());
            }
            terms.push(self.test()?);
        }
        if matches!(self.text(), "and" | "or") {
            return Err(self.error("and와 or가 섞인 식은 먼저 판단할 조건을 괄호로 묶으세요."));
        }
        Ok(Expr {
            kind: ExprKind::Logic {
                and: op == "and",
                terms,
            },
            span: self.span(start),
        })
    }
    fn test(&mut self) -> Result<Expr> {
        let start = self.current().span.start;
        if self.eat("not") {
            return Ok(Expr {
                kind: ExprKind::Not(Box::new(self.atom()?)),
                span: self.span(start),
            });
        }
        let left = self.atom()?;
        if !matches!(self.text(), "==" | "!=" | "<" | "<=" | ">" | ">=") {
            return Ok(left);
        }
        let op = self.take().text.to_owned();
        let right = self.atom()?;
        Ok(Expr {
            kind: ExprKind::Compare(Box::new(left), op, Box::new(right)),
            span: self.span(start),
        })
    }
    fn atom(&mut self) -> Result<Expr> {
        self.nested(|p| {
            let start = p.current().span.start;
            let kind = match p.text() {
                "true" | "false" => ExprKind::Bool(p.take().text == "true"),
                "None" => {
                    p.take();
                    ExprKind::None
                }
                "Some" | "(" => {
                    let some = p.eat("Some");
                    p.expect("(")?;
                    let inner = Box::new(p.expr()?);
                    p.expect(")")?;
                    if some {
                        ExprKind::Some(inner)
                    } else {
                        ExprKind::Group(inner)
                    }
                }
                s if s.starts_with('"') => ExprKind::Text(decode(p.take())),
                "-" => {
                    p.take();
                    ExprKind::Int(format!("-{}", p.number()?.text))
                }
                s if s.as_bytes().first().is_some_and(u8::is_ascii_digit) => {
                    ExprKind::Int(p.take().text.to_owned())
                }
                s if s.as_bytes().first().is_some_and(u8::is_ascii_uppercase) => {
                    let name = p.name(true)?;
                    if p.eat(".") {
                        ExprKind::Variant(Variant {
                            owner: name,
                            item: p.name(true)?,
                        })
                    } else {
                        p.expect("(")?;
                        let fields = p.list(",", ")", |p| {
                            let name = p.name(false)?;
                            p.expect(":")?;
                            Ok((name, p.expr()?))
                        })?;
                        ExprKind::Init(name, fields)
                    }
                }
                _ => {
                    let name = p.name(false)?;
                    let value = if p.text() == "(" {
                        p.call(name, false)?
                    } else {
                        Expr {
                            span: name.span,
                            kind: ExprKind::Name(name),
                        }
                    };
                    return p.project(value);
                }
            };
            Ok(Expr {
                kind,
                span: p.span(start),
            })
        })
    }
}
