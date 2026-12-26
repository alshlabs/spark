import { rx } from "../libs/rx.ts";
import type { BackendService } from "./backend.service.ts";

/** The signed-in user. */
export class UserService {
  /** Empty until loaded, and if loading failed. */
  @rx accessor email = "";
  @rx accessor fullName = "";
  @rx accessor error = "";
  /** Whether loading has finished, even if it failed. */
  @rx accessor loaded = false;
  #backend: BackendService;

  constructor(backend: BackendService) {
    this.#backend = backend;
  }

  get firstName(): string {
    return this.fullName.split(" ")[0];
  }

  /** Of the first and last name. */
  get initials(): string {
    const names = this.fullName.split(" ");
    return [names[0], ...names.slice(1).slice(-1)]
      .map((name) => [...name][0] ?? "")
      .join("");
  }

  /** Rejects with the message to show if the name can't be saved. */
  async rename(name: string) {
    this.fullName = await this.#backend.saveName(name);
  }

  async load() {
    try {
      const { email, name } = await this.#backend.me();
      this.email = email;
      this.fullName = name ?? nameFromEmail(email);
      this.error = "";
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loaded = true;
    }
  }
}

/** `jane.doe@…` is "Jane Doe". */
function nameFromEmail(email: string): string {
  return email
    .split("@")[0]
    .split(".")
    .filter(Boolean)
    .join(" ")
    .replace(/(^|[ -])\p{L}/gu, (start) => start.toUpperCase());
}
