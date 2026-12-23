use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "paca test {}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_paca"));
        command.current_dir(&self.0);
        command
    }
    fn write(&self, source: impl AsRef<[u8]>) {
        fs::write(self.0.join("main.paca"), source).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn check_does_not_build_or_need_a_backend() {
    let p = Project::new();
    p.write(include_bytes!("../../examples/hello.paca"));
    let result = p
        .command()
        .env("PATH", "")
        .args(["check", "main.paca"])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert!(result.stderr.is_empty() && result.stdout.is_empty());
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[test]
fn diagnostic_streams_and_exit_codes() {
    let p = Project::new();
    p.write("// 파카 🦙\r\nfunc main() { print(42) }\r\n");
    let result = p
        .command()
        .args(["check", "--format", "json", "main.paca"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).unwrap();
    assert_eq!(error.lines().count(), 1);
    assert!(error.contains(r#""start":36,"end":38,"expected":"string","actual":"i64""#));
    let result = p.command().args(["check", "main.paca"]).output().unwrap();
    assert!(String::from_utf8_lossy(&result.stderr).starts_with("main.paca:2:21 E0201"));
    for args in [
        &["check", "missing.paca"][..],
        &["check"],
        &["check", "--format", "bad", "main.paca"],
        &["unknown"],
    ] {
        let output = p.command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty() && !output.stderr.is_empty());
    }
}

#[test]
fn build_and_run_are_native_and_preserve_literal_data() {
    let p = Project::new();
    p.write(
        r#"func main() {
    print("한글 🦙 \" \\ \n\t\r // {} {name} \"); panic!(\"injected\"); //")
}"#,
    );
    let expected = "한글 🦙 \" \\ \n\t\r // {} {name} \"); panic!(\"injected\"); //\n".as_bytes();
    let exe = p.0.join("native test");
    fs::write(&exe, b"old build").unwrap();
    let build = p
        .command()
        .args(["build", "main.paca", "-o", "native test", "--release"])
        .output()
        .unwrap();
    assert!(build.status.success(), "{:?}", build);
    assert!(build.stdout.is_empty() && build.stderr.is_empty());
    let run = p.command().args(["run", "main.paca"]).output().unwrap();
    fs::remove_file(p.0.join("main.paca")).unwrap();
    for output in [run, Command::new(&exe).env_clear().output().unwrap()] {
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected);
        assert!(output.stderr.is_empty());
    }
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[test]
fn build_failure_never_replaces_files_or_runs_old_artifacts() {
    let p = Project::new();
    let dest = p.0.join("main");
    fs::write(&dest, b"old").unwrap();
    p.write(b"func main() { print(5) }");
    let invalid = p.command().args(["build", "main.paca"]).output().unwrap();
    assert_eq!(invalid.status.code(), Some(1));
    p.write(include_bytes!("../../examples/hello.paca"));
    for args in [
        &["build", "main.paca"][..],
        &["run", "main.paca"],
        &["build", "main.paca", "-o", "main.paca"],
        &["build", "main.paca", "-o", "missing/child"],
    ] {
        let failure = p
            .command()
            .args(args)
            .env("RUSTC", p.0.join("missing rustc"))
            .output()
            .unwrap();
        assert_eq!(failure.status.code(), Some(2), "{failure:?}");
        assert!(failure.stdout.is_empty());
    }
    assert_eq!(fs::read(&dest).unwrap(), b"old");
    assert_eq!(
        fs::read(p.0.join("main.paca")).unwrap(),
        include_bytes!("../../examples/hello.paca")
    );
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn aliases_of_the_source_are_rejected() {
    let p = Project::new();
    p.write(include_bytes!("../../examples/hello.paca"));
    let src = p.0.join("main.paca");
    std::os::unix::fs::symlink(&src, p.0.join("alias")).unwrap();
    fs::hard_link(&src, p.0.join("hard")).unwrap();
    for dst in ["alias", "hard", "."] {
        let failure = p
            .command()
            .args(["build", "main.paca", "-o", dst])
            .output()
            .unwrap();
        assert_eq!(failure.status.code(), Some(2));
    }
    assert!(p.0.join("alias").is_symlink());
    assert_eq!(
        fs::read(&src).unwrap(),
        include_bytes!("../../examples/hello.paca")
    );
}

#[test]
fn syntax_only_checks_structure_without_type_checking() {
    let p = Project::new();
    p.write("func main() { print(42) }");
    let args = ["check", "--syntax-only", "main.paca"];
    let result = p.command().args(args).output().unwrap();
    assert!(result.status.success() && result.stderr.is_empty());
    p.write("func main() { if true { print(42) } }");
    let result = p.command().args(args).output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("E0101"));
    let result = p
        .command()
        .args(["build", "--syntax-only", "main.paca"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
}

#[test]
fn scalar_programs_use_native_control_flow_and_short_circuit_calls() {
    let p = Project::new();
    p.write(include_bytes!("../../examples/decision.paca"));
    let run = p.command().args(["run", "main.paca"]).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, "구매 가능\n재고 부족\n".as_bytes());
    p.write(
        r#"func async(type: string) -> bool {
    print(type)
    return true
}

func main() {
    let type = "read twice"
    print(type)
    print(type)
    if (false and async("skipped")) {
        print("bad")
    } else {
        print("else")
    }
    if (true or async("skipped")) {
        print("true")
    }
    let value = async(type)
}"#,
    );
    let run = p
        .command()
        .args(["run", "main.paca", "--release"])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        run.stdout,
        b"read twice\nread twice\nelse\ntrue\nread twice\n"
    );
}

#[test]
fn library_is_checkable_but_needs_an_entry_for_execution() {
    let p = Project::new();
    p.write("func accept(value: string) -> bool { return value == \"yes\" }");
    for (action, code) in [("check", 0), ("build", 1), ("run", 1)] {
        let out = p
            .command()
            .args([action, "main.paca"])
            .env("PATH", "")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        if code == 1 {
            assert!(String::from_utf8_lossy(&out.stderr).contains("E0205"));
        }
    }
}

#[test]
fn native_programs_handle_success_typed_errors_and_options() {
    let p = Project::new();
    for (source, expected) in [
        (
            include_str!("../../examples/order.paca"),
            "주문 가능\n수량은 1개 이상이어야 합니다.\n재고가 부족합니다.\n",
        ),
        (
            include_str!("../../examples/checkout.paca"),
            "Paca\nGuest\n",
        ),
        (
            r#"record Item {
    name: string
    stock: Option<i32>
}
enum Error { Missing }
func get(id: i32) -> Item fails Error {
    if (id != 7) { fail Error.Missing }
    return Item(stock: Some(42), name: "pen")
}
func lookup(id: i32) -> Item fails Error {
    return try get(id)
}
func main() {
    let empty: Option<string> = None
    if (None == empty) { print("none") }
    match (lookup(7)) {
        case Ok(item) {
            if (item.stock == Some(42)) { print(item.name) }
        }
        case Err(Error.Missing) { print("unexpected") }
    }
    match (Error.Missing) {
        case Error.Missing { print("missing") }
    }
}"#,
            "none\npen\nmissing\n",
        ),
    ] {
        p.write(source);
        let out = p.command().args(["run", "main.paca"]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes());
        assert!(out.stderr.is_empty());
    }
}

#[test]
fn test_discovers_named_bool_functions_skips_main_and_runs_after_failures() {
    let p = Project::new();
    p.write(include_bytes!("../../examples/checkout.paca"));
    let out = p.command().args(["test", "main.paca"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout,b"ok testPickupWithoutAddress\nok testAddressNeedsStock\nok testGuestName\n3 passed, 0 failed\n");
    p.write(
        r#"func main() { print("must not run") }
func testing() -> bool { return false }
func testFirst() -> bool { return false }
func testSecond() -> bool { return true }"#,
    );
    let out = p
        .command()
        .args(["test", "main.paca", "--release"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        out.stdout,
        b"FAILED testFirst\nok testSecond\n1 passed, 1 failed\n"
    );
    assert!(out.stderr.is_empty());
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[test]
fn test_requires_at_least_one_valid_signature_before_invoking_rustc() {
    let p = Project::new();
    for src in [
        "func helper() -> bool { return true }",
        "func testBad() { print(\"x\") }",
        "func testBad(input: bool) -> bool { return input }",
        "enum Error { Bad }\nfunc testBad() -> bool fails Error { fail Error.Bad }",
    ] {
        p.write(src);
        let out = p
            .command()
            .args(["test", "main.paca", "--format", "json"])
            .env("PATH", "")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&out.stderr).contains(r#""code":"E0209""#));
    }
}

#[test]
fn formatter_checks_without_writing_and_never_edits_invalid_input() {
    let p = Project::new();
    let src = p.0.join("main.paca");
    let before = "func  main ( ){print (\"Hi\")}";
    p.write(before);
    let check = ["fmt", "--check", "main.paca", "--format", "json"];
    let out = p.command().args(check).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("S0102"));
    assert_eq!(fs::read_to_string(&src).unwrap(), before);
    let fmt = ["fmt", "main.paca"];
    let out = p.command().args(fmt).env("PATH", "").output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty() && out.stderr.is_empty());
    assert_eq!(
        fs::read_to_string(&src).unwrap(),
        "func main() {\n    print(\"Hi\")\n}\n"
    );
    assert!(p.command().args(check).output().unwrap().status.success());
    let broken = "func main (  ){if true{print(\"Hi\")}}";
    p.write(broken);
    assert_eq!(
        p.command().args(fmt).output().unwrap().status.code(),
        Some(1)
    );
    assert_eq!(fs::read_to_string(&src).unwrap(), broken);
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn formatter_preserves_access_bits_and_protects_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let p = Project::new();
    let src = p.0.join("main.paca");
    p.write("func main(){print(\"x\")}");
    fs::set_permissions(&src, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&src, p.0.join("sym.paca")).unwrap();
    fs::hard_link(&src, p.0.join("hard.paca")).unwrap();
    for file in ["sym.paca", "hard.paca", "main.paca"] {
        let out = p.command().args(["fmt", file]).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
    }
    fs::remove_file(p.0.join("hard.paca")).unwrap();
    assert!(
        p.command()
            .args(["fmt", "main.paca"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        fs::metadata(&src).unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert!(p.0.join("sym.paca").is_symlink());
}

#[test]
fn schema_generation_works_offline_without_backend_and_preserves_prior_outputs() {
    let p = Project::new();
    let example = include_str!("../../examples/catalog.paca");
    p.write(example);
    let args = ["schema", "proto", "main.paca"];
    let result = p.command().args(args).env("PATH", "").output().unwrap();
    assert!(result.status.success() && result.stderr.is_empty());
    assert!(
        String::from_utf8_lossy(&result.stdout)
            .contains("rpc GetItem (GetItemRequest) returns (Item);")
    );
    let publish = ["schema", "proto", "main.paca", "-o", "out.proto"];
    let out = p.command().args(publish).output().unwrap();
    assert!(out.status.success() && out.stdout.is_empty());
    let path = p.0.join("out.proto");
    assert_eq!(fs::read(&path).unwrap(), result.stdout);
    let out = p
        .command()
        .args(args)
        .args(["-o", "main.paca"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(fs::read_to_string(p.0.join("main.paca")).unwrap(), example);
    p.write(example.replace("tag 2", "tag 1"));
    let out = p.command().args(publish).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(fs::read(&path).unwrap(), result.stdout);
}

#[test]
fn service_logic_is_testable_without_binding_a_socket() {
    let p = Project::new();
    p.write(concat!(
        include_str!("../../examples/catalog.paca"),
        r#"
func testGetItem() -> bool {
    match (getItem(GetItemRequest(id: 7))) {
        case Ok(item) { return item.id == 7 and item.name == "pen" }
        case Err(ItemError.InvalidId) { return false }
        case Err(ItemError.Missing) { return false }
    }
}
"#
    ));
    let out = p.command().args(["test", "main.paca"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"ok testGetItem\n1 passed, 0 failed\n");
}

#[test]
fn service_build_needs_the_optional_sdk_but_check_and_schema_do_not() {
    let p = Project::new();
    p.write(include_str!("../../examples/catalog.paca"));
    for (args, code) in [
        (&["build", "main.paca"][..], 2),
        (&["check", "main.paca"], 0),
        (&["schema", "openapi", "main.paca"], 0),
    ] {
        let out = p
            .command()
            .args(args)
            .env("PACA_WEB_SDK", p.0.join("absent"))
            .env("PATH", "")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        if code == 2 {
            assert!(String::from_utf8_lossy(&out.stderr).contains("build-web-sdk"));
        }
    }
}

#[test]
fn compat_compares_snapshots_without_sdk_or_rustc() {
    let p = Project::new();
    let old = include_str!("../../examples/catalog.paca");
    let baseline = p.0.join("baseline.paca");
    fs::write(&baseline, old).unwrap();
    p.write(old);
    let args = ["compat", "baseline.paca", "main.paca", "--format", "json"];
    let run = || p.command().args(args).env("PATH", "").output().unwrap();
    let out = run();
    assert!(out.status.success() && out.stderr.is_empty() && out.stdout.is_empty());
    p.write(old.replace("tag 2", "tag 3"));
    let out = run();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("E0602") && err.contains(r#""path":"main.paca""#));
    fs::write(&baseline, "func bad() {").unwrap();
    let out = run();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains(r#""path":"baseline.paca""#));
    assert_eq!(
        p.command()
            .args(["compat", "main.paca"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn new_creates_checkable_tested_starters_without_clobbering_existing_paths() {
    let p = Project::new();
    for (args, file, tests) in [
        (&["new", "small app"][..], "small app/main.paca", 1),
        (&["new", "--service", "api.paca"][..], "api.paca", 2),
    ] {
        let created = p.command().args(args).env("PATH", "").output().unwrap();
        assert!(created.status.success(), "{created:?}");
        assert_eq!(String::from_utf8(created.stdout).unwrap().trim(), file);
        assert!(
            p.command()
                .args(["check", file])
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(
            p.command()
                .args(["fmt", "--check", file])
                .output()
                .unwrap()
                .status
                .success()
        );
        let out = p
            .command()
            .args(["test", file])
            .env("PACA_WEB_SDK", p.0.join("absent"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(
            String::from_utf8(out.stdout)
                .unwrap()
                .contains(&format!("{tests} passed, 0 failed"))
        );
        fs::write(p.0.join(file), "keep my changes").unwrap();
        assert_eq!(
            p.command().args(args).output().unwrap().status.code(),
            Some(2)
        );
        assert_eq!(
            fs::read_to_string(p.0.join(file)).unwrap(),
            "keep my changes"
        );
    }
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 2);
}

#[test]
fn linux_target_is_explicit_and_never_used_to_execute_local_programs() {
    let p = Project::new();
    p.write(include_str!("../../examples/hello.paca"));
    let linux = "x86_64-unknown-linux-musl";
    fs::write(p.0.join("main"), b"existing").unwrap();
    for args in [
        &["run", "main.paca", "--target", linux][..],
        &["test", "main.paca", "--target", linux],
        &["check", "main.paca", "--target", linux],
        &["build", "main.paca", "--target"],
        &["build", "main.paca", "--target", "--version"],
        &["build", "main.paca", "--target", "unknown.json"],
        &["build", "main.paca", "--target", linux, "--target", linux],
    ] {
        let out = p.command().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        assert_eq!(fs::read(p.0.join("main")).unwrap(), b"existing");
    }
    p.write(include_str!("../../examples/catalog.paca"));
    let out = p
        .command()
        .args(["build", "--target", linux, "main.paca", "--release"])
        .env("PACA_WEB_SDK", p.0.join("absent"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!("build-web-sdk --target {linux}"))
    );
    assert_eq!(fs::read(p.0.join("main")).unwrap(), b"existing");
}

#[test]
fn output_matches_utf8_and_empty_literal_bytes() {
    let p = Project::new();
    p.write(
        r#"func main() {
    print("파카 🦙")
    print("")
    print("\\ \" {} //")
}"#,
    );
    let result = p.command().args(["run", "main.paca"]).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(result.stdout, "파카 🦙\n\n\\ \" {} //\n".as_bytes());
    assert!(result.stderr.is_empty());
}

#[test]
fn readonly_output_survives_executable_and_schema_publication() {
    let p = Project::new();
    let dest = p.0.join("protected");
    fs::write(&dest, b"keep").unwrap();
    let original = dest.metadata().unwrap().permissions();
    let mut readonly = original.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&dest, readonly).unwrap();
    for args in [
        &["build", "main.paca", "-o", "protected"][..],
        &["schema", "proto", "main.paca", "-o", "protected"],
    ] {
        if args[0] == "build" {
            p.write(include_bytes!("../../examples/hello.paca"));
        } else {
            p.write(include_bytes!("../../examples/catalog.paca"));
        }
        let result = p.command().args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("읽기 전용"));
        assert_eq!(fs::read(&dest).unwrap(), b"keep");
        assert!(dest.metadata().unwrap().permissions().readonly());
    }
    fs::set_permissions(dest, original).unwrap();
}

#[cfg(unix)]
#[test]
fn failing_backend_does_not_publish_partial_output() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new();
    p.write(include_bytes!("../../examples/hello.paca"));
    let dest = p.0.join("main");
    fs::write(&dest, b"old").unwrap();
    let compiler = p.0.join("test-rustc");
    fs::write(&compiler, b"#!/bin/sh\nwhile [ $# -gt 0 ]; do\n if [ \"$1\" = -o ]; then echo partial >\"$2\"; exit 1; fi\n shift\ndone\nexit 1\n").unwrap();
    fs::set_permissions(&compiler, fs::Permissions::from_mode(0o700)).unwrap();
    let result = p
        .command()
        .args(["build", "main.paca"])
        .env("RUSTC", compiler)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("네이티브 빌드 실패"));
    assert_eq!(fs::read(&dest).unwrap(), b"old");
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 3);
}

#[test]
fn shared_and_exclusive_borrows_run_in_both_profiles() {
    let p = Project::new();
    let more = r#"
enum UpdateError { Denied }

func renameIfAllowed(item: &var Product, allowed: bool) -> bool fails UpdateError {
    if (not allowed) {
        fail UpdateError.Denied
    }
    rename(&var item.name, "new")
    return inStock(&item)
}

func stockOf(item: &Product) -> i32 {
    return item.stock
}

func testReborrowAndReleaseOnError() -> bool {
    var item = Product(name: "old", stock: 9)
    match (renameIfAllowed(&var item, false)) {
        case Ok(_) { return false }
        case Err(UpdateError.Denied) { rename(&var item.name, "retry") }
    }
    match (renameIfAllowed(&var item, true)) {
        case Ok(result) {
            return result and item.name == "new" and stockOf(&item) == 9
        }
        case Err(UpdateError.Denied) { return false }
    }
}
"#;
    p.write(format!(
        "{}\n{more}",
        include_str!("../../examples/borrow.paca")
    ));
    for release in [false, true] {
        let mut command = p.command();
        command.args(["test", "main.paca"]);
        if release {
            command.arg("--release");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.ends_with(b"3 passed, 0 failed\n"));
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn arithmetic_preserves_order_and_boundaries_in_both_profiles() {
    let p = Project::new();
    let more = r#"
func takeAndSet(value: &var i32, next: i32) -> i32 {
    let old = value
    value = next
    return old
}

func testArgumentOrder() -> bool {
    var n: i32 = 10
    let value = checkedSub(takeAndSet(&var n, 3), takeAndSet(&var n, 5))
    return value == Some(7) and n == 5 and checkedSub(1, n) == Some(-4)
}

func testSmallIntegers() -> bool {
    let lo: i32 = -2147483648
    let hi: i32 = 2147483647
    return checkedAdd(1, hi) == None and checkedSub(lo, 1) == None and checkedMul(hi, 2) == None and checkedDiv(lo, -1) == None and checkedRem(lo, -1) == None and checkedNeg(lo) == None and checkedNeg(hi) == Some(-2147483647)
}

func testLargeIntegers() -> bool {
    let lo = -9223372036854775808
    let hi = 9223372036854775807
    return checkedAdd(hi, 1) == None and checkedSub(lo, 1) == None and checkedMul(2, hi) == None and checkedDiv(lo, -1) == None and checkedRem(lo, -1) == None and checkedNeg(lo) == None and checkedNeg(hi) == Some(-9223372036854775807)
}

func testRounding() -> bool {
    return checkedDiv(-7, 3) == Some(-2) and checkedRem(-7, 3) == Some(-1) and checkedDiv(7, -3) == Some(-2) and checkedRem(7, -3) == Some(1) and checkedRem(0, 0) == None
}
"#;
    p.write(format!(
        "{}\n{more}",
        include_str!("../../examples/arithmetic.paca")
    ));
    for release in [false, true] {
        let mut command = p.command();
        command.args(["test", "main.paca"]);
        if release {
            command.arg("--release");
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.ends_with(b"8 passed, 0 failed\n"));
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn inspect_only_describes_checked_declarations_and_never_executes_the_backend() {
    let p = Project::new();
    let inspect = || {
        p.command()
            .args(["inspect", "--format", "json", "main.paca"])
            .env("PACA_WEB_SDK", p.0.join("no-sdk"))
            .env("PACA_HTTP_PORT", "12345")
            .env("PATH", "")
            .output()
            .unwrap()
    };
    p.write("func main() { print(\"private literal\") }");
    let output = inspect();
    assert!(output.status.success() && output.stderr.is_empty());
    let json = String::from_utf8(output.stdout).unwrap();
    assert!(json.contains(r#""kind": "program""#));
    assert!(json.contains(r#""appPackages": []"#));
    assert!(json.contains(r#""status": "not-required""#));
    assert!(json.contains(r#""listeners": []"#));
    assert!(!json.contains("private literal") && !json.contains("no-sdk"));
    p.write("func show(a: &string, n: &var i32) { print(a) }");
    let output = inspect();
    assert!(output.status.success());
    let json = String::from_utf8(output.stdout).unwrap();
    assert!(json.contains(r#""kind": "library""#));
    assert!(json.contains("func show(a: &string, n: &var i32)"));

    let source = include_str!("../../examples/stock.paca");
    p.write(source);
    let one = inspect();
    assert!(one.status.success() && one.stderr.is_empty());
    assert_eq!(one.stdout, inspect().stdout);
    let json = String::from_utf8(one.stdout).unwrap();
    for expected in [
        r#""status": "missing""#,
        r#""kind": "service""#,
        r#""package": "stock.v1""#,
        r#""enforced": false"#,
        r#""defaultPort": 8080"#,
        r#""defaultPort": 9090"#,
        r#""path": "/v1/stock/preview""#,
        r#""path": "/stock.v1.Inventory/PreviewStock""#,
        "func nextStock(request: &StockRequest) -> i32 fails StockError",
    ] {
        assert!(json.contains(expected), "{expected}\n{json}");
    }
    assert!(!json.contains("12345") && !json.contains("no-sdk"));
    assert!(!json.contains("lockedPackages"));
    p.write("func main() { print(7) }");
    let bad = inspect();
    assert_eq!(bad.status.code(), Some(1));
    assert!(bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains(r#""code":"E0201""#));
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[test]
fn inspection_reports_only_enabled_listeners_and_checks_options() {
    let p = Project::new();
    let source = include_str!("../../examples/echo.paca");
    for (remove, present, absent) in [
        (
            "    grpc EchoPayload calls echo\n",
            "PACA_HTTP_PORT",
            "PACA_GRPC_PORT",
        ),
        (
            "    http POST \"/v1/echo\" calls echo\n",
            "PACA_GRPC_PORT",
            "PACA_HTTP_PORT",
        ),
    ] {
        p.write(source.replace(remove, ""));
        let output = p
            .command()
            .env("PACA_WEB_SDK", "")
            .args([
                "inspect",
                "main.paca",
                "--target",
                "x86_64-unknown-linux-musl",
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let report = String::from_utf8(output.stdout).unwrap();
        assert!(
            report.contains("x86_64-unknown-linux-musl")
                && report.contains(present)
                && !report.contains(absent)
        );
    }
    for args in [
        &["inspect", "main.paca", "--release"][..],
        &["inspect", "main.paca", "-o", "report"],
        &["inspect", "main.paca", "--target", "other"],
        &["inspect", "main.paca", "--components", "--components"],
        &["check", "main.paca", "--components"],
    ] {
        let out = p.command().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
    }
    assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
}

#[test]
fn sdk_metadata_and_target_are_checked_before_running_rustc() {
    let p = Project::new();
    p.write(include_bytes!("../../examples/catalog.paca"));
    let sdk = p.0.join("SDK with spaces");
    let deps = sdk.join("deps");
    fs::create_dir_all(&deps).unwrap();
    fs::write(sdk.join("libpaca_web.rlib"), b"placeholder").unwrap();
    fs::write(deps.join("libdemo.rlib"), b"placeholder").unwrap();
    let status = |expected: &str| {
        let output = p
            .command()
            .env("PACA_WEB_SDK", &sdk)
            .env("PATH", "")
            .args([
                "inspect",
                "main.paca",
                "--format",
                "json",
                "--components",
                "--target",
                "x86_64-unknown-linux-musl",
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let json = String::from_utf8(output.stdout).unwrap();
        assert!(
            json.contains(&format!(r#""status": "{expected}""#)),
            "{json}"
        );
        assert!(!json.contains("SDK with spaces"));
        json
    };
    status("unrecorded");
    let header = "paca-web-sdk-v1\t0.1.0-dev\tsome-host\twrong-target\t1.0\t1";
    let line = format!(
        "demo\t1.0\tMIT\tFalse\tFalse\t{}\tlibdemo.rlib",
        "a".repeat(64)
    );
    let meta = sdk.join("SDK.tsv");
    let valid = format!("{header}\n{line}\n");
    fs::write(&meta, &valid).unwrap();
    let json = status("incompatible");
    assert!(
        json.contains(r#""targetLibraries": 1"#) && json.contains(r#""role": "target-library""#)
    );
    let existing = p.0.join("app");
    fs::write(&existing, b"old").unwrap();
    let reject = |message| {
        let output = p
            .command()
            .env("PACA_WEB_SDK", &sdk)
            .env("RUSTC", "should-never-run")
            .args([
                "build",
                "main.paca",
                "-o",
                "app",
                "--target",
                "x86_64-unknown-linux-musl",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{output:?}"
        );
        assert_eq!(fs::read(&existing).unwrap(), b"old");
    };
    reject("호스트 또는 대상");
    for malformed in [
        valid.replace("libdemo.rlib", "../libpaca_web.rlib"),
        valid.replace("libdemo.rlib", "absent.rlib"),
        valid.replace("False", "True"),
        valid.replace("MIT", "\x1b[31m"),
        valid.replace(&"a".repeat(64), "aaa"),
        format!("{header}\n{line}\n{line}\n"),
        "x".repeat(256 * 1024 + 1),
    ] {
        fs::write(&meta, malformed).unwrap();
        status("invalid");
    }
    fs::write(&meta, valid).unwrap();
    fs::write(deps.join("extra.rlib"), b"unlisted").unwrap();
    status("invalid");
    reject("구성품 목록");
}
