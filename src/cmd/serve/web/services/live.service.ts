import { rx } from "../libs/rx.ts";
import { type BackendService, HttpError } from "./backend.service.ts";
import type { ChatsService } from "./chats.service.ts";

const MAX_DELAY = 30_000;

/** Keeps the chats in step with the user's other tabs and devices. */
export class LiveService {
  /** The login has expired, so changes no longer arrive. */
  @rx accessor signedOut = false;
  #backend: BackendService;
  #chats: ChatsService;

  constructor(backend: BackendService, chats: ChatsService) {
    this.#backend = backend;
    this.#chats = chats;
  }

  /** Follows the changes, reconnecting as needed, until the login expires. */
  async follow() {
    let email = "";
    for (let failures = 0; ; failures++) {
      try {
        for await (const event of this.#backend.events()) {
          if (event.type === "ready") {
            // Someone else signed in from another tab.
            if (email && event.email !== email) return location.reload();
            email = event.email;
            failures = 0;
            void this.#chats.refresh();
          } else if (event.type === "chat") {
            this.#chats.changed(event);
          } else if (event.type === "deleted") {
            this.#chats.deleted(event.id);
          }
        }
      } catch (err) {
        if (err instanceof HttpError && err.status === 401) {
          this.signedOut = true;
          return;
        }
        console.warn("live updates:", err);
      }
      // Random, so the tabs don't all return at once after a deploy.
      const delay = Math.min(MAX_DELAY, 1000 * 2 ** failures);
      await reconnectTime(delay * (0.5 + Math.random() / 2));
    }
  }
}

/** Resolves after `delay` ms, or when the tab is shown or comes online. */
function reconnectTime(delay: number): Promise<void> {
  return new Promise((resolve) => {
    const listening = new AbortController();
    const { signal } = listening;
    const done = () => {
      clearTimeout(timer);
      listening.abort();
      resolve();
    };
    const timer = setTimeout(done, delay);
    window.addEventListener("online", done, { signal });
    document.addEventListener(
      "visibilitychange",
      () => {
        if (!document.hidden) done();
      },
      { signal },
    );
  });
}
