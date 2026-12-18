use super::{
    adapter::{from_steel, to_steel},
    read_all, write,
};
#[test]
fn steel_round_trip() {
    let forms = read_all(
        r#"; comment
 (hook test (x) (define f (lambda (y) y)) (if x 'allow 'deny)) #(1 #t "å") (x . 3) ()"#,
    )
    .unwrap();
    let rendered: Vec<_> = forms
        .iter()
        .map(|v| write(&from_steel(&to_steel(v).unwrap()).unwrap()))
        .collect();
    assert_eq!(
        rendered,
        [
            "(hook test (x) (define f (lambda (y) y)) (if x (quote allow) (quote deny)))",
            r#"#(1 #t "å")"#,
            "(x . 3)",
            "()"
        ]
    );
}
#[test]
fn rejects_invalid_data() {
    assert!(read_all("(foo").is_err());
    assert!(from_steel(&steel::SteelVal::Void).is_err());
}
