use std::path::Path;

use oxc::allocator::Allocator;
use oxc::ast::ast::SourceType;
use oxc::ast::ast::Statement;
use oxc::codegen::Codegen;
use oxc::diagnostics::GraphicalReportHandler;
use oxc::diagnostics::GraphicalTheme;
use oxc::diagnostics::NamedSource;
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::transformer::TransformOptions;
use oxc::transformer::Transformer;

/// Strips the types from the TypeScript module `source`, and returns it with the specifiers of the
/// modules it still imports or re-exports from. `Err` holds the rendered diagnostics, labelled
/// with `path`.
pub(crate) fn transform(
  source: &str,
  path: &Path,
) -> Result<(String, Vec<String>), String> {
  let allocator = Allocator::default();

  let parse_result = Parser::new(&allocator, source, SourceType::ts()).parse();
  if !parse_result.errors.is_empty() {
    return Err(render_errors(&parse_result.errors, path, source));
  }
  let mut program = parse_result.program;

  let scoping_result = SemanticBuilder::new().build(&program);
  if !scoping_result.errors.is_empty() {
    return Err(render_errors(&scoping_result.errors, path, source));
  }
  let scoping = scoping_result.semantic.into_scoping();

  let build_result = Transformer::new(&allocator, path, &TransformOptions::default())
    .build_with_scoping(scoping, &mut program);
  if !build_result.errors.is_empty() {
    return Err(render_errors(&build_result.errors, path, source));
  }

  let mut imports = Vec::new();
  for statement in &program.body {
    let specifier = match statement {
      Statement::ImportDeclaration(import) => &import.source,
      Statement::ExportAllDeclaration(export) => &export.source,
      Statement::ExportNamedDeclaration(export) => match &export.source {
        Some(source) => source,
        None => continue,
      },
      _ => continue,
    };
    imports.push(specifier.value.to_string());
  }
  Ok((Codegen::new().build(&program).code, imports))
}

fn render_errors(
  errors: &[OxcDiagnostic],
  path: &Path,
  source: &str,
) -> String {
  let reporter = GraphicalReportHandler::new_themed(GraphicalTheme::unicode_nocolor())
    .with_context_lines(3)
    .with_cause_chain()
    .with_width(100);
  let named_source =
    NamedSource::new(path.display().to_string(), source.to_owned()).with_language("TypeScript");

  let mut output = String::new();
  for err in errors {
    let with_source = err.clone().with_source_code(named_source.clone());
    if reporter
      .render_report(&mut output, with_source.as_ref())
      .is_err()
    {
      output.push_str(&err.to_string());
    }
    output.push_str("\n\n");
  }
  output
}
