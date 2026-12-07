(() => {
  const states = new WeakMap();

  const abortError = (name, message) => {
    const error = new Error(message);
    error.name = name;
    return error;
  };

  const abortReason = (value) =>
    value === undefined ? abortError("AbortError", "signal is aborted without reason") : value;

  const abort = (signal, value) => {
    const state = states.get(signal);
    if (state.aborted) return;
    state.aborted = true;
    state.reason = value;
    const listeners = [...state.listeners];
    const onabort = state.onabort;
    state.listeners.clear();
    const event = { type: "abort", target: signal, currentTarget: signal, timeStamp: Date.now() };
    for (const listener of listeners) listener.call(signal, event);
    if (typeof onabort === "function") onabort.call(signal, event);
  };

  class AbortSignal {
    constructor() {
      states.set(this, { aborted: false, reason: undefined, listeners: new Set(), onabort: null });
    }

    get aborted() {
      return states.get(this).aborted;
    }

    get reason() {
      return states.get(this).reason;
    }

    get onabort() {
      return states.get(this).onabort;
    }

    set onabort(handler) {
      states.get(this).onabort = handler;
    }

    throwIfAborted() {
      const state = states.get(this);
      if (state.aborted) throw state.reason;
    }

    addEventListener(type, callback) {
      if (type === "abort" && typeof callback === "function") {
        states.get(this).listeners.add(callback);
      }
    }

    removeEventListener(type, callback) {
      if (type === "abort") states.get(this).listeners.delete(callback);
    }

    static abort(value) {
      const signal = new AbortSignal();
      abort(signal, abortReason(value));
      return signal;
    }

    static timeout(ms) {
      const controller = new AbortController();
      setTimeout(() => controller.abort(abortError("TimeoutError", "signal timed out")), ms);
      return controller.signal;
    }
  }

  class AbortController {
    constructor() {
      Object.defineProperty(this, "signal", { value: new AbortSignal(), enumerable: true });
    }

    abort(value) {
      abort(this.signal, abortReason(value));
    }
  }

  globalThis.AbortController = AbortController;
  globalThis.AbortSignal = AbortSignal;
})();
