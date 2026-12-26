import { rx } from "../libs/rx.ts";
import type { BackendService, ChatRequest, Model } from "./backend.service.ts";

const DEFAULT_LEVEL = "medium";

/** The models the user may use, and the one messages go to. */
export class ModelsService {
  @rx accessor available: Model[] = [];
  /** Empty until `available` has loaded. */
  @rx accessor selected = "";
  /** The level the user picked, which the selected model may not have. */
  @rx accessor preferredLevel = DEFAULT_LEVEL;
  @rx accessor error = "";
  /** Whether loading `available` has finished, even if it failed. */
  @rx accessor loaded = false;
  #backend: BackendService;
  #loading: Promise<void> | undefined;

  constructor(backend: BackendService) {
    this.#backend = backend;
  }

  /** The name to show for a model; empty until the list has loaded. */
  label(name: string): string {
    if (this.available.length === 0 && !this.error) return "";
    return this.available.find((m) => m.name === name)?.label ?? name;
  }

  /** The selected model's reasoning levels. */
  get levels(): string[] {
    const model = this.available.find((m) => m.name === this.selected);
    return model?.reasoningLevels ?? [];
  }

  /** Whether the selected model reads images. */
  get readsImages(): boolean {
    const model = this.available.find((m) => m.name === this.selected);
    return !!model?.capabilities.includes("image");
  }

  /** The reasoning level messages use. */
  get level(): string {
    const { levels, preferredLevel } = this;
    if (levels.length === 0 || levels.includes(preferredLevel))
      return preferredLevel;
    return levels.includes(DEFAULT_LEVEL) ? DEFAULT_LEVEL : levels[0];
  }

  /** What a message sends for the selected model, once the list has loaded. */
  async options(): Promise<
    Omit<ChatRequest, "conversation" | "message" | "images" | "files">
  > {
    await this.#loading;
    const model = this.available.find((m) => m.name === this.selected);
    return {
      model: this.selected,
      reasoningLevel: this.levels.length > 0 ? this.level : undefined,
      ...model?.settings,
    };
  }

  load() {
    this.#loading = this.#load();
  }

  async #load() {
    try {
      this.available = await this.#backend.models();
      if (!this.available.some((m) => m.name === this.selected))
        this.selected = this.available[0]?.name ?? "";
      this.error = "";
    } catch (err) {
      this.error = err instanceof Error ? err.message : String(err);
    } finally {
      this.loaded = true;
    }
  }
}
