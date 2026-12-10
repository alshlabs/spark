(() => {
  const store = (getItem, setItem, removeItem, clear) => {
    const number = async (key, integer) => {
      const value = (await getItem(String(key))) ?? null;
      if (value === null) return null;
      const parsed = Number(value);
      if (
        value.trim() === "" ||
        !Number.isFinite(parsed) ||
        (integer && !Number.isInteger(parsed))
      ) {
        throw new TypeError(
          `storage item "${key}" is not ${integer ? "an integer" : "a number"}: ${value}`,
        );
      }
      return parsed;
    };
    return {
      async getString(key) {
        return (await getItem(String(key))) ?? null;
      },
      async getInt(key) {
        return number(key, true);
      },
      async getFloat(key) {
        return number(key, false);
      },
      async getJSON(key) {
        const value = (await getItem(String(key))) ?? null;
        return value === null ? null : JSON.parse(value);
      },
      async setString(key, value) {
        if (typeof value !== "string") {
          throw new TypeError(`setString("${key}") needs a string`);
        }
        await setItem(String(key), value);
      },
      async setInt(key, value) {
        if (!Number.isInteger(value)) {
          throw new TypeError(`setInt("${key}") needs an integer`);
        }
        await setItem(String(key), String(value));
      },
      async setFloat(key, value) {
        if (typeof value !== "number" || !Number.isFinite(value)) {
          throw new TypeError(`setFloat("${key}") needs a finite number`);
        }
        await setItem(String(key), String(value));
      },
      async setJSON(key, value) {
        const text = JSON.stringify(value);
        if (text === undefined) {
          throw new TypeError(`setJSON("${key}") needs a value JSON can hold`);
        }
        await setItem(String(key), text);
      },
      async removeItem(key) {
        await removeItem(String(key));
      },
      async clear() {
        await clear();
      },
    };
  };

  globalThis.session = {
    workflow_run_id: __session_workflow_run_id__,
    cancel: __session_cancel__,
    async setTitle(title) {
      const text = String(title).trim();
      if (text === "") {
        throw new TypeError("session.setTitle needs a title that is not empty");
      }
      await __session_set_title__(text);
    },
    storage: store(
      __storage_session_get_item__,
      __storage_session_set_item__,
      __storage_session_remove_item__,
      __storage_session_clear__,
    ),
  };
  const { getString, getInt, getFloat, getJSON } = store(__workflow_env_get__);
  globalThis.workflow = {
    workflow_id: __workflow_workflow_id__,
    storage: store(
      __storage_workflow_get_item__,
      __storage_workflow_set_item__,
      __storage_workflow_remove_item__,
      __storage_workflow_clear__,
    ),
    env: Object.freeze({ getString, getInt, getFloat, getJSON }),
  };
  globalThis.spark = Object.freeze({
    public_url: __spark_public_url__ ?? null,
    async cancelWorkflowRun(id) {
      if (String(id) === __session_workflow_run_id__) {
        throw new Error("cancelWorkflowRun cannot cancel its own run; use session.cancel()");
      }
      return __spark_cancel_workflow_run__(String(id));
    },
    concurrency: Object.freeze({
      async claim(key) {
        await __spark_concurrency_claim__(String(key));
      },
    }),
  });
})();
