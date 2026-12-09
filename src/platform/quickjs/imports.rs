use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use rquickjs::Ctx;
use rquickjs::Module;
use rquickjs::loader::ImportAttributes;
use rquickjs::loader::Loader;
use rquickjs::loader::Resolver;
use rquickjs::module::Declared;

use super::QuickJsError;
use super::typescript;

const EXTENSIONS: [&str; 4] = ["ts", "mts", "js", "mjs"];

/// Where a script's imports may come from.
pub struct ImportRoot<'a> {
  /// The directory the script's own relative imports resolve against.
  pub dir: &'a Path,
  /// The directory every imported file must be inside, after following symlinks.
  pub root: &'a Path,
}

/// Maps an importing module's name and an import specifier to the imported module's name.
pub(super) struct ModuleResolver(HashMap<(String, String), String>);

/// The compiled code of every imported module, by name.
pub(super) struct ModuleLoader(HashMap<String, String>);

/// Compiles the script `code`, named `name`, and every module it imports, directly or not. Files
/// are read here, before the script runs, so a script can only import statically.
pub(super) async fn compile(
  code: &str,
  name: &str,
  imports: Option<ImportRoot<'_>>,
) -> Result<(String, ModuleResolver, ModuleLoader), QuickJsError> {
  let (code, specifiers) =
    typescript::transform(code, Path::new(name)).map_err(QuickJsError::TypeScript)?;
  let mut resolved = HashMap::new();
  let mut modules = HashMap::new();
  let Some(first) = specifiers.first() else {
    return Ok((code, ModuleResolver(resolved), ModuleLoader(modules)));
  };
  let import_error = |importer: &str, specifier: &str, source: io::Error| QuickJsError::Import {
    importer: importer.to_owned(),
    specifier: specifier.to_owned(),
    source,
  };
  let Some(imports) = imports else {
    let source = io::Error::new(
      io::ErrorKind::Unsupported,
      "this script cannot import files",
    );
    return Err(import_error(name, first, source));
  };
  let root = tokio::fs::canonicalize(imports.root)
    .await
    .map_err(|source| import_error(name, first, source))?;

  let mut pending = vec![(name.to_owned(), imports.dir.to_path_buf(), specifiers)];
  while let Some((importer, dir, specifiers)) = pending.pop() {
    for specifier in specifiers {
      let (path, module) = resolve(&root, &dir, &specifier)
        .await
        .map_err(|source| import_error(&importer, &specifier, source))?;
      if !modules.contains_key(&module) {
        let source = tokio::fs::read_to_string(&path)
          .await
          .map_err(|source| import_error(&importer, &specifier, source))?;
        let (code, specifiers) =
          typescript::transform(&source, Path::new(&module)).map_err(QuickJsError::TypeScript)?;
        modules.insert(module.clone(), code);
        let dir = path.parent().unwrap_or(&root).to_path_buf();
        pending.push((module.clone(), dir, specifiers));
      }
      resolved.insert((importer.clone(), specifier), module);
    }
  }
  Ok((code, ModuleResolver(resolved), ModuleLoader(modules)))
}

/// The file `specifier` names, relative to `dir`, and its module name: its path from `root`,
/// starting with `/` so it never matches the script's own name.
async fn resolve(
  root: &Path,
  dir: &Path,
  specifier: &str,
) -> io::Result<(PathBuf, String)> {
  if !specifier.starts_with("./") && !specifier.starts_with("../") {
    return Err(io::Error::new(
      io::ErrorKind::InvalidInput,
      "only paths starting with ./ or ../ can be imported",
    ));
  }
  let extension = Path::new(specifier)
    .extension()
    .and_then(|extension| extension.to_str());
  if !extension.is_some_and(|extension| EXTENSIONS.contains(&extension)) {
    return Err(io::Error::new(
      io::ErrorKind::InvalidInput,
      "the path must end in .ts, .mts, .js or .mjs",
    ));
  }
  let path = tokio::fs::canonicalize(dir.join(specifier)).await?;
  let Ok(relative) = path.strip_prefix(root) else {
    return Err(io::Error::new(
      io::ErrorKind::PermissionDenied,
      "the file is outside the directory imports are allowed from",
    ));
  };
  let Some(relative) = relative.to_str() else {
    return Err(io::Error::new(
      io::ErrorKind::InvalidData,
      "the path is not UTF-8",
    ));
  };
  let module = format!("/{relative}");
  Ok((path, module))
}

impl Resolver for ModuleResolver {
  fn resolve<'js>(
    &mut self,
    _ctx: &Ctx<'js>,
    base: &str,
    name: &str,
    _attributes: Option<ImportAttributes<'js>>,
  ) -> rquickjs::Result<String> {
    // Every static import was resolved before the script ran; anything else is a dynamic import.
    match self.0.get(&(base.to_owned(), name.to_owned())) {
      Some(module) => Ok(module.clone()),
      None => Err(rquickjs::Error::new_resolving_message(
        base,
        name,
        "only static imports are supported",
      )),
    }
  }
}

impl Loader for ModuleLoader {
  fn load<'js>(
    &mut self,
    ctx: &Ctx<'js>,
    name: &str,
    _attributes: Option<ImportAttributes<'js>>,
  ) -> rquickjs::Result<Module<'js, Declared>> {
    // QuickJS loads a module once and caches it by name.
    match self.0.remove(name) {
      Some(code) => Module::declare(ctx.clone(), name, code),
      None => Err(rquickjs::Error::new_loading(name)),
    }
  }
}
