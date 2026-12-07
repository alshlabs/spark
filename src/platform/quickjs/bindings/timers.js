(() => {
  const sleep = __sleep__;
  const pending = new Set();
  let nextId = 1;

  globalThis.setTimeout = (callback, ms, ...args) => {
    const id = nextId++;
    pending.add(id);
    sleep(Number(ms)).then(() => {
      if (!pending.delete(id)) return;
      callback(...args);
    });
    return id;
  };

  globalThis.clearTimeout = (id) => {
    pending.delete(Number(id));
  };
})();
