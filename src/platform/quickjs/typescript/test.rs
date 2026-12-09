use std::path::Path;

use super::transform;

#[test]
fn strips_types() {
  let input = include_str!("./fixtures/basic_input.ts");
  let expected = include_str!("./fixtures/basic_output.js");

  assert_eq!(
    transform(input, Path::new("foo.ts")),
    Ok((expected.to_owned(), Vec::new()))
  );
}

#[test]
fn removes_type_imports() {
  let input = include_str!("./fixtures/import_input.ts");
  let expected = include_str!("./fixtures/import_output.js");

  assert_eq!(
    transform(input, Path::new("foo.ts")),
    Ok((expected.to_owned(), Vec::new()))
  );
}

#[test]
fn lists_value_imports_and_re_exports() {
  let input = "import type { A } from './types.ts';\nimport { b } from './b.ts';\nexport * from './c.js';\nexport { d } from './d.mjs';\nexport type { E } from './e.ts';\nexport const f: A = b;\n";

  let (_, imports) = transform(input, Path::new("foo.ts")).unwrap();

  assert_eq!(imports, ["./b.ts", "./c.js", "./d.mjs"]);
}
