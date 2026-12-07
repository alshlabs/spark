(() => {
  const listeners = new WeakMap();
  const dispatches = new WeakMap();

  const state = (target) => {
    let found = listeners.get(target);
    if (!found) {
      found = new Map();
      listeners.set(target, found);
    }
    return found;
  };

  const readOptions = (value) => {
    if (typeof value === "object" && value !== null) {
      return { capture: Boolean(value.capture), once: Boolean(value.once) };
    }
    return { capture: Boolean(value), once: false };
  };

  const invoke = (target, callback, event) => {
    try {
      if (typeof callback === "function") callback.call(target, event);
      else callback.handleEvent(event);
    } catch (error) {
      console.error(error);
    }
  };

  class Event {
    constructor(type, init = {}) {
      if (arguments.length === 0) throw new TypeError("Event needs a type");
      this.type = String(type);
      this.bubbles = Boolean(init.bubbles);
      this.cancelable = Boolean(init.cancelable);
      this.composed = Boolean(init.composed);
      this.target = null;
      this.currentTarget = null;
      this.eventPhase = Event.NONE;
      this.defaultPrevented = false;
      this.timeStamp = Date.now();
      this.isTrusted = false;
      dispatches.set(this, { dispatching: false, stopped: false, stoppedImmediately: false });
    }

    preventDefault() {
      if (this.cancelable) this.defaultPrevented = true;
    }

    stopPropagation() {
      dispatches.get(this).stopped = true;
    }

    stopImmediatePropagation() {
      const state = dispatches.get(this);
      state.stopped = true;
      state.stoppedImmediately = true;
    }

    composedPath() {
      return this.currentTarget === null ? [] : [this.currentTarget];
    }
  }

  Event.NONE = 0;
  Event.CAPTURING_PHASE = 1;
  Event.AT_TARGET = 2;
  Event.BUBBLING_PHASE = 3;

  const dispatch = (target, event) => {
    if (!(event instanceof Event)) throw new TypeError("dispatchEvent needs an Event");
    const flags = dispatches.get(event);
    if (!flags || flags.dispatching) {
      throw new TypeError("the event is already being dispatched");
    }
    flags.dispatching = true;
    flags.stopped = false;
    flags.stoppedImmediately = false;
    event.target = target;
    event.currentTarget = target;
    event.eventPhase = Event.AT_TARGET;

    for (const entry of [...(state(target).get(event.type) ?? [])]) {
      if (flags.stoppedImmediately) break;
      if (entry.once) remove(target, event.type, entry);
      invoke(target, entry.callback, event);
    }

    const handler = target[`on${event.type}`];
    if (!flags.stoppedImmediately && typeof handler === "function") {
      invoke(target, handler, event);
    }

    event.currentTarget = null;
    event.eventPhase = Event.NONE;
    flags.dispatching = false;
    return !event.defaultPrevented;
  };

  const remove = (target, type, entry) => {
    const found = listeners.get(target);
    const entries = found?.get(type);
    if (!entries) return;
    const kept = entries.filter((candidate) => candidate !== entry);
    if (kept.length === 0) found.delete(type);
    else found.set(type, kept);
  };

  class EventTarget {
    constructor() {
      listeners.set(this, new Map());
    }

    addEventListener(type, callback, options) {
      if (typeof callback !== "function" && typeof callback?.handleEvent !== "function") {
        return;
      }
      const { capture, once } = readOptions(options);
      const key = String(type);
      const found = state(this);
      const entries = found.get(key) ?? [];
      if (entries.some((entry) => entry.callback === callback && entry.capture === capture)) {
        return;
      }
      found.set(key, [...entries, { callback, capture, once }]);
    }

    removeEventListener(type, callback, options) {
      const { capture } = readOptions(options);
      const entries = listeners.get(this)?.get(String(type)) ?? [];
      for (const entry of entries) {
        if (entry.callback === callback && entry.capture === capture) {
          remove(this, String(type), entry);
          return;
        }
      }
    }

    dispatchEvent(event) {
      return dispatch(this, event);
    }
  }

  class CustomEvent extends Event {
    constructor(type, init = {}) {
      if (arguments.length === 0) throw new TypeError("CustomEvent needs a type");
      super(type, init);
      this.detail = init.detail === undefined ? null : init.detail;
    }
  }

  globalThis.Event = Event;
  globalThis.CustomEvent = CustomEvent;
  globalThis.EventTarget = EventTarget;
})();
