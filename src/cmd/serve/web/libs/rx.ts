import {
  useEffect,
  useRef,
  useReducer,
  useContext,
  useState,
} from "preact/hooks";
import {
  h,
  render,
  createContext,
  type ComponentChild,
  type ComponentType,
  type ContainerNode,
} from "preact";

const ON_CHANGE = Symbol("ON_CHANGE");

type Callback = () => unknown;

type Subscription = {
  callback: Callback;
};

export class Reactive {
  #subscriptions = new Set<Subscription>();
  #children = new Set<Reactive>();

  next() {
    for (const subscription of this.#subscriptions) {
      subscription.callback();
    }
  }

  subscribe(callback: Callback): () => void {
    const subscription: Subscription = { callback };
    this.#add(subscription);
    return () => this.#remove(subscription);
  }

  #add(subscription: Subscription): void {
    if (this.#subscriptions.has(subscription)) {
      return;
    }
    this.#subscriptions.add(subscription);
    for (const child of this.#children) {
      child.#add(subscription);
    }
  }

  #remove(subscription: Subscription): void {
    if (!this.#subscriptions.delete(subscription)) {
      return;
    }
    for (const child of this.#children) {
      child.#remove(subscription);
    }
  }

  addChild(child: Reactive | undefined): void {
    if (!child || this.#children.has(child)) {
      return;
    }
    this.#children.add(child);
    for (const subscription of this.#subscriptions) {
      child.#add(subscription);
    }
  }

  removeChild(child: Reactive | undefined): void {
    if (!child || !this.#children.delete(child)) {
      return;
    }
    for (const subscription of this.#subscriptions) {
      child.#remove(subscription);
    }
  }
}

/**
 * Per-object reactive state: a root subject (fires on any tracked property
 * change) plus one subject per tracked property. Every property subject is a
 * child of the root, so changing a property fans out to root subscribers via
 * the same child-link machinery used for nested models.
 */
interface RxState {
  root: Reactive;
  props: Map<PropertyKey, Reactive>;
}

export function rx<T extends object, V>(
  target: ClassAccessorDecoratorTarget<T, V>,
  context: ClassAccessorDecoratorContext<T, V>,
) {
  const key = context.name;

  return {
    get(this: T): V {
      return target.get.call(this);
    },
    set(this: T, value: V) {
      const previous = target.get.call(this);
      if (previous === value) {
        return;
      }

      const subject = propertySubject(this, key);
      subject.removeChild(asReactive(previous));
      target.set.call(this, value);
      subject.addChild(asReactive(value));
      subject.next();
    },
    init(this: T, initialValue: V): V {
      propertySubject(this, key).addChild(asReactive(initialValue));
      return initialValue;
    },
  };
}

/**
 * Returns the `Reactive` subject owned by a `@rx`-decorated value, if any.
 * A value is trackable if it is a `Reactive` itself, or an object whose own
 * state was initialized by the `@rx` decorator (see `getOrInit`).
 */
function asReactive(value: unknown): Reactive | undefined {
  if (value instanceof Reactive) {
    return value;
  }
  if (value !== null && typeof value === "object" && ON_CHANGE in value) {
    return getOrInit(value).root;
  }
  return undefined;
}

function getOrInit<T extends object>(self: T): RxState {
  const holder = self as { [ON_CHANGE]?: RxState };
  if (!holder[ON_CHANGE]) {
    Object.defineProperty(holder, ON_CHANGE, {
      value: { root: new Reactive(), props: new Map<PropertyKey, Reactive>() },
      configurable: false,
      writable: false,
      enumerable: false,
    });
  }
  return holder[ON_CHANGE]!;
}

/**
 * Returns the subject for a single property, creating it (and linking it as a
 * child of the object's root subject) on first use.
 */
function propertySubject(self: object, key: PropertyKey): Reactive {
  const state = getOrInit(self);
  let subject = state.props.get(key);
  if (!subject) {
    subject = new Reactive();
    state.props.set(key, subject);
    state.root.addChild(subject);
  }
  return subject;
}

// ---------------------------------------------------------------------------
// Mutation-observing proxies for arrays and plain objects
// ---------------------------------------------------------------------------

const PROXY = Symbol("PROXY");

interface ProxyState {
  raw: object;
  /** The proxy wrapping `raw` (set immediately after construction). */
  proxy: object;
  /** Cache of raw child value -> wrapped child proxy. */
  proxies: WeakMap<object, unknown>;
  /** Subjects pending notification within the current microtask. */
  dirty: Set<Reactive>;
  /** Whether a flush has been scheduled for this microtask. */
  scheduled: boolean;
}

const PROXY_STATE = Symbol("PROXY_STATE");

/**
 * Wraps a raw child value in a proxy if it is a mutable container. Primitives,
 * functions, and already-tracked (`@rx`/proxy) values are returned as-is.
 *
 * The wrapped child's root subject is linked as a child of `parentRoot`, so
 * mutations deep inside a nested container fan out to parent subscribers.
 */
function wrapValue(
  state: ProxyState,
  parentRoot: Reactive,
  value: unknown,
): unknown {
  if (value === null || typeof value !== "object") {
    return value;
  }
  // Already a trackable container (@rx object or another proxy): link it.
  if (ON_CHANGE in (value as object)) {
    parentRoot.addChild(asReactive(value));
    return value;
  }
  const cached = state.proxies.get(value);
  if (cached !== undefined) {
    return cached;
  }
  const childState = createProxyState(value);
  state.proxies.set(value, childState.proxy);
  parentRoot.addChild(getOrInit(childState.proxy).root);
  return childState.proxy;
}

/**
 * Links every trackable element of a raw array into the proxy's state, so
 * `@rx` objects and nested proxies pushed/spliced in emit through the array.
 * Native array mutators bypass the `set` trap, so this re-establishes links.
 */
function linkArrayElements(
  state: ProxyState,
  proxy: object,
  raw: unknown[],
): void {
  const root = getOrInit(proxy).root;
  for (let i = 0; i < raw.length; i++) {
    const element = raw[i];
    if (element === null || typeof element !== "object") {
      continue;
    }
    const tracked = asReactive(element);
    if (tracked) {
      root.addChild(tracked);
      continue;
    }
    // A plain nested container: wrap it so its mutations propagate too.
    wrapValue(state, root, element);
  }
}

/** Marks `subject` (and any ancestor) dirty and schedules a microtask flush. */
function markDirty(state: ProxyState, subject: Reactive): void {
  state.dirty.add(subject);
  if (state.scheduled) {
    return;
  }
  state.scheduled = true;
  queueMicrotask(() => {
    state.scheduled = false;
    const subjects = [...state.dirty];
    state.dirty.clear();
    for (const s of subjects) {
      s.next();
    }
  });
}

const ARRAY_MUTATORS = new Set<PropertyKey>([
  "push",
  "pop",
  "shift",
  "unshift",
  "splice",
  "sort",
  "reverse",
  "fill",
  "copyWithin",
]);

function createProxyState(raw: object): ProxyState {
  // If this raw object was already wrapped, reuse its state so identity and
  // subscriptions stay consistent and the non-configurable properties below
  // aren't redefined.
  const existing = (raw as { [PROXY_STATE]?: ProxyState })[PROXY_STATE];
  if (existing) {
    return existing;
  }

  const state: ProxyState = {
    raw,
    proxy: raw,
    proxies: new WeakMap(),
    dirty: new Set(),
    scheduled: false,
  };

  const proxy: object = new Proxy(raw, {
    get(target, key, receiver) {
      if (key === PROXY) {
        return proxy;
      }
      if (key === PROXY_STATE) {
        return state;
      }
      // Read state straight off the raw target so we never re-enter this trap
      // via `getOrInit`'s existence check (`ON_CHANGE in self`).
      if (key === ON_CHANGE) {
        return (target as { [ON_CHANGE]?: RxState })[ON_CHANGE];
      }
      const value = Reflect.get(target, key, receiver);

      // Return mutator wrappers for arrays so a single `push`/`splice` coalesces
      // its burst of index writes into one notification.
      if (Array.isArray(target) && ARRAY_MUTATORS.has(key)) {
        return (...args: unknown[]) => {
          const result = (value as (...a: unknown[]) => unknown).apply(
            target,
            args,
          );
          // Native mutators write to the raw array, bypassing the `set` trap,
          // so (re)link trackable elements and re-key their subjects here.
          linkArrayElements(state, proxy, target as unknown[]);
          markDirty(state, getOrInit(proxy).root);
          return result;
        };
      }

      return wrapValue(state, getOrInit(proxy).root, value);
    },

    set(target, key, value, receiver) {
      const previous = Reflect.get(target, key);
      if (previous === value) {
        return true;
      }
      const subject = propertySubject(proxy, key);
      subject.removeChild(asReactive(previous));
      const ok = Reflect.set(target, key, value, receiver);
      // Link `@rx` values (or nested proxies) so their future changes propagate.
      subject.addChild(asReactive(value));
      markDirty(state, subject);
      return ok;
    },

    deleteProperty(target, key) {
      if (!Reflect.has(target, key)) {
        return true;
      }
      const ok = Reflect.deleteProperty(target, key);
      markDirty(state, propertySubject(proxy, key));
      return ok;
    },

    has(target, key) {
      // Keep ON_CHANGE visible so `asReactive` recognizes the proxy; the raw
      // target already carries it, so a plain Reflect.has suffices.
      return Reflect.has(target, key);
    },
  });

  state.proxy = proxy;

  // Install the proxy's internal state and a backing RxState so the existing
  // `getOrInit`/`asReactive` machinery treats it like any tracked object.
  Object.defineProperty(raw, PROXY_STATE, { value: state, enumerable: false });
  Object.defineProperty(raw, ON_CHANGE, {
    value: { root: new Reactive(), props: new Map<PropertyKey, Reactive>() },
    configurable: false,
    writable: false,
    enumerable: false,
  });

  return state;
}

/** Creates a reactive proxy over an array. Mutations notify subscribers. */
export function reactiveArray<T>(values: T[] = []): T[] {
  return createProxyState(values).proxy as T[];
}

/** Creates a reactive proxy over a plain object. Mutations notify subscribers. */
export function reactiveObject<T extends object>(values: T): T {
  return createProxyState(values).proxy as T;
}

export function subscribe(target: object, callback: Callback): () => void;
export function subscribe(
  target: object,
  property: PropertyKey,
  callback: Callback,
): () => void;
export function subscribe(
  target: object,
  propertyOrCallback: PropertyKey | Callback,
  maybeCallback?: Callback,
): () => void {
  if (typeof propertyOrCallback === "function") {
    return getOrInit(target).root.subscribe(propertyOrCallback);
  }
  return propertySubject(target, propertyOrCallback).subscribe(maybeCallback!);
}

export interface ViewModelLifecycle {
  onInit?(): void | Promise<void>;
  onDestroy?(): void | Promise<void>;
}

export function useViewModel<T extends object, U extends Array<unknown>>(
  ctor: new (...args: U) => T,
  args: U,
): T {
  const forceUpdate = useReducer(() => ({}), {})[1] as () => void;

  const ref = useRef<T | null>(null);
  if (ref.current === null) {
    ref.current = new ctor(...args);
  }
  const instance = ref.current;

  useEffect(() => {
    const lifecycle = instance as Partial<ViewModelLifecycle>;
    const onChange = () => forceUpdate();
    const unsubscribe = subscribe(instance, onChange);
    lifecycle.onInit?.();
    return () => {
      lifecycle.onDestroy?.();
      unsubscribe();
    };
  }, [instance]);

  return instance;
}

export function useReactive<T extends object>(instance: T): T {
  const forceUpdate = useReducer(() => ({}), {})[1] as () => void;

  useEffect(() => {
    const onChange = () => forceUpdate();
    const unsubscribe = subscribe(instance, onChange);
    return () => {
      unsubscribe();
    };
  }, [instance]);

  return instance;
}

export const InjectContext = createContext<Provider>(
  // @ts-expect-error
  null,
);

export class Provider extends Map<any, any> {
  static Provider = InjectContext.Provider;

  provide(token: any, value: any) {
    this.set(token, value);
  }
}

export function useInjectContext(): Provider {
  return useContext(InjectContext);
}

export function useInject<C extends new (...args: any[]) => any>(
  key: C,
): InstanceType<C>;
export function useInject<T>(key: any): T;
export function useInject<T extends unknown>(key: any): T {
  const target = useContext(InjectContext).get(key);
  if (!target) {
    try {
      throw new Error(`[PROVIDER] Nothing provided for ${key}`);
    } catch (error) {
      throw new Error(`[PROVIDER] Nothing provided for |failed to parse|`);
    }
  }

  return target;
}

interface Unsubscribable {
  unsubscribe(): void;
}

interface Observer<T> {
  next: (value: T) => void;
}

interface Subscribable<T> {
  subscribe(observer: Observer<T>): Unsubscribable;
}

interface BehaviorLike<T> extends Subscribable<T> {
  getValue(): T;
}

export function useAsync<T>(x: BehaviorLike<T>): T;
export function useAsync<T>(x: Subscribable<T>, defaultValue: T): T;
export function useAsync<T>(
  x: Subscribable<T> | BehaviorLike<T>,
  defaultValue?: T,
): T {
  const [v, setV] = useState<T>(() =>
    "getValue" in x ? x.getValue() : (defaultValue as T),
  );

  useEffect(() => {
    const s = x.subscribe({ next: (value) => setV(() => value) });
    return () => s.unsubscribe();
  }, [x]);

  return v;
}

type Query = Record<string, string>;
type Handler = (query: Query) => unknown | Promise<unknown>;
type Route = { pattern: URLPattern; handler: Handler };

type OutletState = {
  routes: Route[];
  onClose: () => void;
  /** The outlet's route in the current URL. */
  current?: string;
};

function matchRoute(routes: Route[], pathname: string) {
  for (const { pattern, handler } of routes) {
    const match = pattern.exec({ pathname });
    if (!match) continue;

    const params: Query = {};
    for (const [key, value] of Object.entries(match.pathname.groups)) {
      if (value !== undefined) params[key] = value;
    }
    return { handler, params };
  }
  return null;
}

/**
 * Matches the URL's path against the page routes. Named outlets are independent
 * routes in brackets at the end of the path, separated by `//`:
 *
 *   /chat/42(settings/account//sidebar:help)
 *
 * A route without a name belongs to the default outlet. Brackets have no
 * special meaning until an outlet is registered.
 */
export class Router {
  #routes: Route[] = [];
  #outlets = new Map<string, OutletState>();
  #defaultOutlet: string | undefined;
  #currentPage: string | undefined;

  path(pattern: string, handler: Handler): void {
    this.#routes.push({
      pattern: new URLPattern({ pathname: pattern }),
      handler,
    });
  }

  /** `onClose` runs when the outlet leaves the URL or its route is unknown. */
  outlet(
    name: string,
    options: { default?: boolean; onClose: () => void },
  ): { path: (pattern: string, handler: Handler) => void } {
    const routes: Route[] = [];
    this.#outlets.set(name, { routes, onClose: options.onClose });
    if (options.default) this.#defaultOutlet = name;

    return {
      path: (pattern, handler) => {
        routes.push({
          pattern: new URLPattern({ pathname: pattern }),
          handler,
        });
      },
    };
  }

  /**
   * The current URL with the given outlets changed; `null` closes one. Routes
   * must already be URL-encoded, including any brackets.
   */
  href(outlets: Record<string, string | null>): string {
    const { page, outlets: open } = this.#parse(location.pathname);
    for (const [name, route] of Object.entries(outlets)) {
      if (route === null) open.delete(name);
      else open.set(name, route.replace(/^\//, ""));
    }

    const group = [...open]
      .map(([name, route]) =>
        name === this.#defaultOutlet ? route : `${name}:${route}`,
      )
      .join("//");
    return page + (group && `(${group})`) + location.search + location.hash;
  }

  #parse(pathname: string): { page: string; outlets: Map<string, string> } {
    const outlets = new Map<string, string>();
    const match = this.#outlets.size
      ? /^(.*)\(([^()]*)\)$/.exec(pathname)
      : null;
    if (!match) return { page: pathname, outlets };

    for (const part of match[2].split("//")) {
      const named = /^([\w-]+):(.*)$/.exec(part);
      const name = named ? named[1] : this.#defaultOutlet;
      const route = named ? named[2] : part;
      if (name && route) outlets.set(name, route);
    }
    return { page: match[1], outlets };
  }

  #resolve(
    href: string,
  ): { outletsOnly: boolean; run: () => Promise<unknown> } | null {
    const url = new URL(href);
    const { page, outlets } = this.#parse(url.pathname);
    const pageMatch = matchRoute(this.#routes, page);
    if (!pageMatch) return null;

    const changed = [...this.#outlets].filter(
      ([name, outlet]) => outlet.current !== outlets.get(name),
    );
    // Navigating to the same URL runs the page's handler again.
    const currentPage = page + url.search;
    const outletsOnly = currentPage === this.#currentPage && changed.length > 0;

    const run = () => {
      const running: unknown[] = [];

      if (!outletsOnly) {
        this.#currentPage = currentPage;
        running.push(
          pageMatch.handler({
            ...Object.fromEntries(url.searchParams),
            ...pageMatch.params, // path params win over ?query
          }),
        );
      }

      for (const [name, outlet] of changed) {
        outlet.current = outlets.get(name);
        const match =
          outlet.current !== undefined
            ? matchRoute(outlet.routes, "/" + outlet.current)
            : null;
        running.push(match ? match.handler(match.params) : outlet.onClose());
      }
      return Promise.all(running);
    };
    return { outletsOnly, run };
  }

  bootstrap(): { disconnect: () => void } {
    const controller = new AbortController();

    navigation.addEventListener(
      "navigate",
      (event) => {
        if (
          !event.canIntercept ||
          event.navigationType === "reload" ||
          event.hashChange ||
          event.downloadRequest !== null
        )
          return;

        const route = this.#resolve(event.destination.url);
        if (!route) return;

        // The page stays as it is when only an outlet changes.
        const reset = route.outletsOnly ? "manual" : "after-transition";
        event.intercept({
          focusReset: reset,
          scroll: reset,
          handler: async () => {
            await route.run();
          },
        });
      },
      { signal: controller.signal },
    );

    this.#resolve(location.href)?.run();

    return { disconnect: () => controller.abort() };
  }
}

export type PreactAppOptions = {
  root?: ContainerNode | null;
};

export class PreactApp {
  #root: ContainerNode;
  #mounted: ComponentChild = null;
  #hasMounted = false;
  #providers: Array<(children: ComponentChild) => ComponentChild> = [];

  constructor({ root }: PreactAppOptions) {
    if (!root) {
      throw new Error("Cannot find root element");
    }
    this.#root = root;
  }

  use<Props extends { value: unknown; children?: ComponentChild }>(
    contextProvider: ComponentType<Props>,
    value: Props["value"],
  ) {
    this.#providers.push((children) =>
      h(contextProvider, { value, children } as Props),
    );

    if (this.#hasMounted) {
      this.#render();
    }
  }

  mount(Component: ComponentChild | ComponentType<Record<PropertyKey, never>>) {
    this.#mounted =
      typeof Component === "function"
        ? h(Component as ComponentType<Record<PropertyKey, never>>, {})
        : Component;
    this.#hasMounted = true;
    this.#render();
  }

  #render() {
    let app = this.#mounted;

    for (const wrap of this.#providers.toReversed()) {
      app = wrap(app);
    }

    render(app, this.#root);
  }
}

export const ROUTER_PARAMS = Symbol("ROUTER_PARAMS");

export type MountContext = {
  mount: (
    Component: ComponentChild | ComponentType<Record<PropertyKey, never>>,
  ) => void;
  unmount: () => void;
  params: Record<string, string>;
};

export type PreactRouterOptions = {
  root?: ContainerNode | null;
};

export type OutletOptions = {
  root?: ContainerNode | null;
  /** Gives this outlet the route without a name: `/chat/42(settings)`. */
  default?: boolean;
};

type MountHandler = (ctx: MountContext) => any | Promise<any>;

export type Outlet = {
  path: (path: string, handler: MountHandler) => void;
};

/** An element with its own app and route params. */
class MountPoint {
  readonly provider: Provider;
  readonly #app: PreactApp;

  constructor(root: ContainerNode | null | undefined, provided?: Provider) {
    this.provider = new Provider(provided);
    this.provider.set(ROUTER_PARAMS, {});
    this.#app = new PreactApp({ root });
    this.#app.use(Provider.Provider, this.provider);
  }

  unmount = () => this.#app.mount(null);

  handle(handler: MountHandler): Handler {
    return (params) => {
      this.provider.set(ROUTER_PARAMS, params);
      return handler({
        mount: (c) => this.#app.mount(c),
        unmount: this.unmount,
        params,
      });
    };
  }
}

export class PreactRouter {
  #router = new Router();
  #page: MountPoint;
  #outlets: MountPoint[] = [];

  constructor({ root }: PreactRouterOptions) {
    this.#page = new MountPoint(root);
    this.inject(PreactRouter, this);
  }

  inject(key: any, value: any) {
    for (const { provider } of [this.#page, ...this.#outlets]) {
      provider.set(key, value);
    }
  }

  path(path: string, handler: MountHandler) {
    this.#router.path(path, this.#page.handle(handler));
  }

  /** Adds a named mount point with its own routes, available on every page. */
  outlet(name: string, options: OutletOptions): Outlet {
    const mountPoint = new MountPoint(options.root, this.#page.provider);
    this.#outlets.push(mountPoint);

    const outlet = this.#router.outlet(name, {
      default: options.default,
      onClose: mountPoint.unmount,
    });
    return {
      path: (path, handler) => outlet.path(path, mountPoint.handle(handler)),
    };
  }

  /** The current URL with some outlets changed; `null` closes one. */
  href(outlets: Record<string, string | null>): string {
    return this.#router.href(outlets);
  }

  /** Closes an outlet: goes back to the page it was opened from, if there is one. */
  closeOutlet(name: string) {
    const url = new URL(this.href({ [name]: null }), location.href);
    const index = navigation.currentEntry?.index ?? 0;
    if (navigation.entries()[index - 1]?.url === url.href) {
      navigation.back();
    } else {
      navigation.navigate(url.href, { history: "replace" });
    }
  }

  bootstrap() {
    this.#router.bootstrap();
  }
}

export const useRouteParams = (): Record<string, string> => {
  return useInject(ROUTER_PARAMS);
};

/** The router. Re-renders when the URL changes, so `href` stays current. */
export function useRouter(): PreactRouter {
  const forceUpdate = useReducer(() => ({}), {})[1] as () => void;

  useEffect(() => {
    const onChange = () => forceUpdate();
    navigation.addEventListener("currententrychange", onChange);
    return () => navigation.removeEventListener("currententrychange", onChange);
  }, []);

  return useInject(PreactRouter);
}
