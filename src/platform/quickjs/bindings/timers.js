(() => {
  const sleep = __sleep__;
  const timers = new Map();
  let nextId = 1;

  const run = async (id, callback, ms, args, interval) => {
    while (true) {
      await sleep(Number(ms));
      if (!timers.has(id)) return;
      if (!interval) timers.delete(id);
      callback(...args);
      if (!interval) return;
    }
  };

  const start = (callback, ms, args, interval) => {
    const id = nextId++;
    timers.set(id, true);
    run(id, callback, ms, args, interval);
    return id;
  };

  const clear = (id) => {
    timers.delete(Number(id));
  };

  globalThis.setTimeout = (callback, ms, ...args) => start(callback, ms, args, false);
  globalThis.setInterval = (callback, ms, ...args) => start(callback, ms, args, true);
  globalThis.clearTimeout = clear;
  globalThis.clearInterval = clear;
})();
