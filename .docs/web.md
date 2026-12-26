# Web

Architecture and conventions for the web UI under `src/cmd/serve/web/`.

# Architecture

Preact with TypeScript (`.tsx`) and SCSS, under `src/cmd/serve/web/`. There is no bundler: the server transpiles `.tsx`, `.ts` and `.scss` per request. Debug builds read the directory from disk; release builds embed it in the binary. Every file in it is public: never put secrets there.

```
web/
  vendor/<library>@<version>/   vendored, pre-bundled dependencies, declared in the import maps in index.html and iframe.html
  docs/                         agent docs, see *Agent docs* in `AGENTS.md`
  libs/                         local libraries: `rx.ts` (reactivity, view models, injection, router)
  components/                   presentational UI components
  partials/                     stateful UI components: overlays, sidebars and similar
  pages/                        one per route
  services/                     injectable classes: shared state and access to external systems
  index.html                    import map, global styles, mount point
  favicon.ico                   the icon at 16, 32 and 48 px, rendered from icon.svg
  icon.svg, icon-512.png        installed-app icons: the source SVG, and a PNG rendered from it
  manifest.json                 web app manifest, makes the UI at `/` installable; the server fills in the name and icon from the config file; linked with `crossorigin="use-credentials"`, or the browser omits the login cookie and gets a 401
  main.tsx                      bootstrap and route table
  style.scss                    style index
```

- `main.tsx` starts the application: it creates the services, provides them for injection and declares every route. Keep it flat, with no abstraction around startup, so the whole of it is visible in one file.
- A third-party module is vendored as a pre-bundled ES module in `vendor/<library>@<version>/` and mapped in the import maps of `index.html` and `iframe.html`. Add it to `package.json` `devDependencies` only for its types.
- The name of every vendored module and font ends in a hash of its content, because the server tells browsers to keep it for a year without asking again: `<name>-<first 8 hex digits of its SHA-256>.<extension>`. When the content changes, rename the file and update what refers to it; a test checks both. Licences keep their plain names.
- Each library is one module, also when it has several entry points: `preact` and `preact/hooks` map to the same file. To build one, in an empty directory with the library and `esbuild` installed, bundle a file `entry.mjs` that re-exports what the UI imports (`export { default } from "mermaid";`, or `export * from "preact"; export * from "preact/hooks";`), then add the hash to its name:

  ```bash
  esbuild entry.mjs --bundle --minify --format=esm --outfile=mermaid.mjs
  ```

- An overlay is a partial mounted in the router's `overlay` outlet, so it opens over any page and has a URL: `/chat/42(settings/tools)`. Build links to it with `useRouter().href({ overlay: "settings/tools" })`; `null` closes it. Relative links don't work.
- No barrel files (`index.ts` re-exports). Import from the file that defines the item.
- Every relative import includes its file extension (`./pages/home.page.tsx`).
- Unknown paths fall back to `index.html` with `200`, so client-side routes work on reload.

## Components

- **Presentational** (`components/`): render props. Hooks only for trivial local state, such as an open/closed toggle.
- **Orchestrating** (`pages/`, `partials/`): MVC with `libs/rx.ts` for reactivity.
  - The view model is a class in the same file as its view. Reactive fields are `@rx accessor` fields; assigning one re-renders the view. Dependencies come in through the constructor, and `onInit`/`onDestroy` handle the lifecycle.
  - The view function gets services with `useInject`, builds its view model with `useViewModel(ViewModel, [deps])`, and renders from it. It calls view model methods instead of holding logic or state itself.
  - Async/await, async iterators and other modern language features are fine.
- **Services** (`services/`): classes that own state shared across views, with reactive state as `@rx accessor` fields, or that wrap an external system (see *Backend access*). The entry point (`main.tsx` or `iframe.tsx`) creates them and provides them for injection. A service that needs another takes it through its constructor.

## Backend access

All HTTP calls to the server go through `BackendService` (`services/backend.service.ts`). Pages, partials, components and other services never call `fetch`.

- **One method per endpoint**, named for what it does (`deleteConversation`), not for its path or HTTP method. It takes and returns typed values, never a `Response`.
- **Wire types live beside it.** Export the request, response and event types from the same file, matching what the server sends: a field the server may omit is optional. View-only state, such as a pending confirmation, stays in the view model's types.
- **No state and no UI decisions.** The service doesn't cache, retry or format for display; its callers do.
- **Failures throw** an `Error` with the server's message, or `HTTP <status>` if there is none. The caller decides what to show.
- **Streams are async generators** of typed events. Parsing stays inside the service, and the caller uses `for await`.
- **Cancellation is an `AbortSignal`** parameter on streams and any other call the user can stop. The caller owns the `AbortController`.
- **Paths start with the service's base**: `/api` for the UI at `/`, and the relative `./api` for the iframe, because the host's proxy decides its prefix.

To add an endpoint: add its types and method to `BackendService`, inject the service with `useInject`, and pass it to the view model's constructor. Update `docs/iframe.md` if the HTTP API changed.

# Validation

A change to `.ts` or `.tsx` is unfinished until it type-checks and is formatted. The verifier runs this procedure:

1. `npm run typecheck`; fix errors.
2. `npm run format`.
3. Repeat from 1 until both pass, at most 5 iterations. Report a short summary: pass, or the remaining error and what was tried.
