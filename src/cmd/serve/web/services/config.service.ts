import { rx } from "../libs/rx.ts";
import type { BackendService } from "./backend.service.ts";

/** The server's settings for the page. */
export class ConfigService {
  /** The app's name; empty until loaded. */
  @rx accessor title = "";
  #backend: BackendService;

  constructor(backend: BackendService) {
    this.#backend = backend;
  }

  async load() {
    try {
      document.title = (await this.#backend.config()).title;
    } catch (err) {
      console.error("loading the config:", err);
    }
    this.title = document.title;
  }
}
