(() => {
  const states = new WeakMap();

  const abortError = (name, message) => {
    const error = new Error(message);
    error.name = name;
    return error;
  };

  const abortReason = (value) =>
    value === undefined ? abortError("AbortError", "signal is aborted without reason") : value;

  class AbortSignal extends EventTarget {
    constructor() {
      super();
      states.set(this, { aborted: false, reason: undefined });
      this.onabort = null;
    }

    get aborted() {
      return states.get(this).aborted;
    }

    get reason() {
      return states.get(this).reason;
    }

    throwIfAborted() {
      const state = states.get(this);
      if (state.aborted) throw state.reason;
    }

    static abort(reason) {
      const controller = new AbortController();
      controller.abort(reason);
      return controller.signal;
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

    abort(reason) {
      const state = states.get(this.signal);
      if (state.aborted) return;
      state.aborted = true;
      state.reason = abortReason(reason);
      this.signal.dispatchEvent(new Event("abort"));
    }
  }

  globalThis.AbortController = AbortController;
  globalThis.AbortSignal = AbortSignal;
})();
