use paca::format_source;

fn stable(input: &str, expected: &str) {
    let result = format_source(input.as_bytes()).unwrap();
    assert_eq!(result, expected);
    assert_eq!(format_source(result.as_bytes()).unwrap(), result);
}

#[test]
fn formats_calls_conditions_generics_comments_and_both_newline_styles() {
    let input = "// 🦙\r\nfunc  foo (a:Option < Option < i32 >>,b:i32)->bool { // comment\r\n// hi\r\nif(not ( 1< b ) and b>0){return true}else{ return false }}\r\nfunc main(){print( \"// { (  \\\")\" )}// end";
    stable(
        input,
        r#"// 🦙
func foo(a: Option<Option<i32>>, b: i32) -> bool { // comment
    // hi
    if (not (1 < b) and b > 0) {
        return true
    } else {
        return false
    }
}

func main() {
    print("// { (  \")")
} // end
"#,
    );
    stable(
        "func main(){ print(// keep\n   \"x\"\n )\n// tail\n}",
        r#"func main() {
    print( // keep
        "x"
    )
    // tail
}
"#,
    );
    stable(
        "package demo.v1\n// hello\nrecord Cat{id:i32\nname:string}\nfunc f()->Cat{return Cat(id:7,name:\"a\")}",
        r#"package demo.v1

// hello
record Cat {
    id: i32
    name: string
}

func f() -> Cat {
    return Cat(id: 7, name: "a")
}
"#,
    );
}

#[test]
fn reference_programs_are_already_formatted() {
    for item in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../examples")).unwrap() {
        let file = item.unwrap().path();
        if file.extension().is_some_and(|x| x == "paca") {
            let text = std::fs::read_to_string(file).unwrap();
            stable(&text, &text);
        }
    }
}

#[test]
fn maintains_nontrivial_grouping_and_comments() {
    stable(
        r#"func f(x:bool,y:bool,z:bool)->bool{return (x or y)and (not z)}"#,
        r#"func f(x: bool, y: bool, z: bool) -> bool {
    return (x or y) and (not z)
}
"#,
    );
    stable(
        r#"func f() {print("one")// 1
// 2
print("three")}// 4
// 5
func g(){print("six")}"#,
        r#"func f() {
    print("one") // 1
    // 2
    print("three")
} // 4

// 5
func g() {
    print("six")
}
"#,
    );
}
