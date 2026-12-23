//! Source-level build information, independent of the native backend.
use crate::{
    native::Target,
    sdk::{self, Component, Inventory, Sdk},
};
use paca::{
    Program,
    ast::{Function, Passing, Type},
    contract::Transport,
    json::{
        Json,
        Json::{Array, Bool, Number, Object},
        Map, obj, text,
    },
};
use std::{fmt::Write, io};

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Endpoint<'a> {
    protocol: &'static str,
    verb: &'a str,
    path: String,
    handler: &'a str,
}

struct Listener {
    protocol: &'static str,
    port: u16,
    env: &'static str,
}

const LISTENERS: [Listener; 2] = [
    Listener {
        protocol: "http",
        port: 8080,
        env: "PACA_HTTP_PORT",
    },
    Listener {
        protocol: "grpc",
        port: 9090,
        env: "PACA_GRPC_PORT",
    },
];

struct Report<'a> {
    kind: &'static str,
    package: Option<&'a str>,
    target: String,
    sdk: Sdk,
    listeners: Vec<Listener>,
    endpoints: Vec<Endpoint<'a>>,
    functions: Vec<String>,
}

pub fn render(
    program: &Program,
    target: Target,
    components: bool,
    json: bool,
) -> io::Result<String> {
    let contract = program.contract();
    let package = contract.package.as_deref();
    let prefix = package.map_or_else(String::new, |name| format!("{name}."));
    let mut endpoints = Vec::new();
    for service in &contract.services {
        for method in &service.methods {
            let (protocol, verb, path) = match &method.transport {
                Transport::Http { verb, path } => ("http", verb.as_str(), path.clone()),
                Transport::Grpc { rpc } => {
                    ("grpc", "unary", format!("/{prefix}{}/{rpc}", service.name))
                }
            };
            endpoints.push(Endpoint {
                protocol,
                verb,
                path,
                handler: &method.handler,
            });
        }
    }
    let listeners = LISTENERS
        .into_iter()
        .filter(|l| endpoints.iter().any(|e| e.protocol == l.protocol))
        .collect();
    let (kind, sdk) = if !contract.services.is_empty() {
        ("service", sdk::resolve(target)?)
    } else if program.functions().iter().any(|f| f.name.text == "main") {
        ("program", Sdk::NotRequired)
    } else {
        ("library", Sdk::NotRequired)
    };
    let report = Report {
        kind,
        package,
        target: target
            .triple()
            .unwrap_or_else(|| format!("host-{}-{}", std::env::consts::ARCH, std::env::consts::OS)),
        sdk,
        listeners,
        endpoints,
        functions: program.functions().iter().map(signature).collect(),
    };
    Ok(if json {
        report.json(components).pretty()
    } else {
        report.text(components)
    })
}

fn signature(f: &Function) -> String {
    let params = f
        .params
        .iter()
        .map(|field| {
            let mode = match field.passing {
                Passing::Value => "",
                Passing::Shared => "&",
                Passing::Exclusive => "&var ",
            };
            format!("{}: {mode}{}", field.name.text, field.ty.label())
        })
        .collect::<Vec<_>>()
        .join(", ");
    let mut result = format!("func {}({params})", f.name.text);
    if f.result != Type::Unit {
        write!(result, " -> {}", f.result.label()).unwrap();
    }
    if let Some(error) = &f.fails {
        write!(result, " fails {}", error.text).unwrap();
    }
    result
}

impl Component {
    fn role(&self) -> &'static str {
        match (self.packaged, self.proc_macro) {
            (true, true) => "host-macro",
            (true, false) => "target-library",
            (false, _) => "not-packaged",
        }
    }

    fn json(&self) -> Json {
        obj([
            ("name", text(&self.name)),
            ("version", text(&self.version)),
            ("license", text(&self.license)),
            ("buildScript", Bool(self.build_script)),
            ("procMacro", Bool(self.proc_macro)),
            ("sourceSha256", text(&self.checksum)),
            (
                "source",
                text(&format!(
                    "https://crates.io/crates/{}/{}",
                    self.name, self.version
                )),
            ),
            ("role", text(self.role())),
        ])
    }
}

impl Inventory {
    fn counts(&self) -> (i64, i64, i64) {
        let count = |role| self.components.iter().filter(|c| c.role() == role).count() as i64;
        (
            self.components.len() as i64,
            count("target-library"),
            count("host-macro"),
        )
    }
}

impl Report<'_> {
    fn json(&self, components: bool) -> Json {
        let mut sdk = Map::from([("status".into(), text(self.sdk.status()))]);
        if let Some(info) = self.sdk.inventory() {
            let (locked, libraries, macros) = info.counts();
            sdk.extend([
                ("version".into(), text(&info.version)),
                ("host".into(), text(&info.host)),
                ("target".into(), text(&info.target)),
                ("rustc".into(), text(&info.rustc)),
                ("lockedPackages".into(), Number(locked)),
                ("targetLibraries".into(), Number(libraries)),
                ("hostMacros".into(), Number(macros)),
            ]);
            if components {
                sdk.insert(
                    "components".into(),
                    Array(info.components.iter().map(Component::json).collect()),
                );
            }
        }
        let listeners = self
            .listeners
            .iter()
            .map(|l| {
                obj([
                    ("protocol", text(l.protocol)),
                    ("address", text("127.0.0.1")),
                    ("defaultPort", Number(l.port.into())),
                    ("portEnv", text(l.env)),
                    ("tls", Bool(false)),
                ])
            })
            .collect();
        let endpoints = self
            .endpoints
            .iter()
            .map(|e| {
                obj([
                    ("protocol", text(e.protocol)),
                    ("method", text(e.verb)),
                    ("path", text(&e.path)),
                    ("handler", text(e.handler)),
                ])
            })
            .collect();
        let mut fields = Map::from([
            ("schema".into(), Number(1)),
            ("compiler".into(), text(VERSION)),
            ("target".into(), text(&self.target)),
            ("kind".into(), text(self.kind)),
            ("appPackages".into(), Array(vec![])),
            ("webSdk".into(), Object(sdk)),
            (
                "permissions".into(),
                obj([
                    ("scope", text("declared-listeners")),
                    ("enforced", Bool(false)),
                    ("listeners", Array(listeners)),
                ]),
            ),
            ("endpoints".into(), Array(endpoints)),
            (
                "functions".into(),
                Array(self.functions.iter().map(|s| text(s)).collect()),
            ),
        ]);
        if let Some(name) = self.package {
            fields.insert("package".into(), text(name));
        }
        Object(fields)
    }

    fn text(&self, components: bool) -> String {
        let mut out = format!("Paca {VERSION}  {}", self.kind);
        if let Some(name) = self.package {
            write!(out, " {name}").unwrap();
        }
        writeln!(
            out,
            "\ntarget       {}\napp packages 0\nweb SDK      {}",
            self.target,
            self.sdk.status()
        )
        .unwrap();
        if let Some(info) = self.sdk.inventory() {
            let (locked, libraries, macros) = info.counts();
            writeln!(
                out,
                "  {}  rustc {}  {} -> {}",
                info.version, info.rustc, info.host, info.target
            )
            .unwrap();
            writeln!(
                out,
                "  {locked} locked packages, {libraries} target libraries, {macros} host macros"
            )
            .unwrap();
            if components {
                for c in &info.components {
                    writeln!(
                        out,
                        "  {} {}  {}  {}",
                        c.name,
                        c.version,
                        c.role(),
                        c.license
                    )
                    .unwrap();
                }
            }
        }
        if !self.listeners.is_empty() {
            writeln!(
                out,
                "\nDeclared listeners (plaintext, no permission enforcement)"
            )
            .unwrap();
            for l in &self.listeners {
                writeln!(
                    out,
                    "  {} 127.0.0.1:{} (default, {})",
                    l.protocol, l.port, l.env
                )
                .unwrap();
                for e in self.endpoints.iter().filter(|e| e.protocol == l.protocol) {
                    writeln!(out, "    {} {} -> {}", e.verb, e.path, e.handler).unwrap();
                }
            }
        }
        if !self.functions.is_empty() {
            writeln!(out, "\nFunctions").unwrap();
            for signature in &self.functions {
                writeln!(out, "  {signature}").unwrap();
            }
        }
        out
    }
}
