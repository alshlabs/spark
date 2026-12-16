import { h } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { RefObject } from "preact";
import {
  BaseWidget,
  ComboWidget,
  ContextMenu,
  LGraph,
  LGraphCanvas,
  LGraphNode,
  LiteGraph,
  TextWidget,
  TitleMode,
} from "@comfyorg/litegraph";
import type {
  IContextMenuValue,
  IFoundSlot,
  INodeOutputSlot,
  ISlotType,
} from "@comfyorg/litegraph";
import {
  listHarnesses,
  listModelApis,
  listSkills,
  THINKING_LEVELS,
} from "../api.ts";
import type {
  Harness,
  NewWorkflow,
  WorkflowLink,
  WorkflowNode,
} from "../api.ts";
import { GridIcon } from "./icons.tsx";

/** The part of a workflow the graph edits. */
export type WorkflowGraphContent = Pick<NewWorkflow, "nodes" | "links">;

/** A webhook trigger node as the graph shows it. */
export type WebhookTrigger = { id: number; title: string; enabled: boolean };

/** A node that starts runs, unless disabled. */
class TriggerNode extends LGraphNode {
  enabled = true;
}

class WebhookTriggerNode extends TriggerNode {
  static override title = "Trigger (Webhook)";

  constructor(title = WebhookTriggerNode.title) {
    super(title);
    this.addOutput("on_event", "json");
    this.setSize([200, this.size[1]]);
  }
}

/** A cron trigger node as the graph shows it. */
export type CronTrigger = {
  id: number;
  title: string;
  schedule: string;
  enabled: boolean;
};

class CronTriggerNode extends TriggerNode {
  static override title = "Trigger (Cron)";

  schedule = "";

  constructor(title = CronTriggerNode.title) {
    super(title);
    this.addOutput("on_event", "json");
    this.setSize([200, this.size[1]]);
  }
}

/** A debug or programmatic trigger node as the graph shows it. */
export type DebugTrigger = { id: number; title: string };

class DebugTriggerNode extends LGraphNode {
  static override title = "Trigger (Debug)";

  constructor(title = DebugTriggerNode.title) {
    super(title);
    this.addOutput("on_event", "*");
    this.setSize([200, this.size[1]]);
  }
}

class ProgrammaticTriggerNode extends LGraphNode {
  static override title = "Trigger (Programmatic)";

  constructor(title = ProgrammaticTriggerNode.title) {
    super(title);
    this.addOutput("body", "text,json");
    this.serialize_widgets = true;
    this.addWidget("text", "name", "", null);
    this.setSize([240, this.computeSize()[1]]);
  }
}

class OnFinishHookNode extends LGraphNode {
  static override title = "Hook (On Finish)";

  constructor(title = OnFinishHookNode.title) {
    super(title);
    this.addOutput("event", "json");
    this.setSize([200, this.size[1]]);
  }
}

class OnErrorHookNode extends LGraphNode {
  static override title = "Hook (On Error)";

  constructor(title = OnErrorHookNode.title) {
    super(title);
    this.addOutput("event", "json");
    this.setSize([200, this.size[1]]);
  }
}

// Filled in place once the graph mounts, so combos already holding these arrays see the update
let harnesses: Harness[] = [];
const harnessNames: string[] = [];
const modelApiNames: string[] = [];
const skillIds: string[] = [];
const skillNamesById = new Map<string, string>();

function modelValue(
  harness: Harness,
  model: Harness["models"][number],
): string {
  return harness.kind === "pi" && model.provider
    ? `${model.provider}/${model.id}`
    : model.id;
}

function addDivider(node: LGraphNode, text: string) {
  node.addCustomWidget({
    type: "divider",
    name: `${text} divider`,
    options: {},
    y: 0,
    value: "",
    serialize: false,
    computeLayoutSize: () => ({ minHeight: 36, maxHeight: 36, minWidth: 0 }),
    draw: (ctx: CanvasRenderingContext2D, _node: LGraphNode, width, y) => {
      const middle = y + 18;
      ctx.save();
      ctx.fillStyle = LiteGraph.WIDGET_SECONDARY_TEXT_COLOR;
      ctx.strokeStyle = LiteGraph.WIDGET_OUTLINE_COLOR;
      ctx.textAlign = "left";
      ctx.textBaseline = "middle";
      ctx.fillText(text, 15, middle);
      const end = 15 + ctx.measureText(text).width + 8;
      ctx.beginPath();
      ctx.moveTo(end, middle);
      ctx.lineTo(width - 15, middle);
      ctx.stroke();
      ctx.restore();
    },
  });
}

// One environment variable: the cross on the left removes it, the left half edits the key, the
// right half the value.
class EnvWidget extends TextWidget {
  override drawWidget(
    ctx: CanvasRenderingContext2D,
    { width, showText = true }: { width: number; showText?: boolean },
  ) {
    const { arrowMargin, arrowWidth, margin } = BaseWidget;
    const { height, y } = this;
    const gap = 6;
    const split = width / 2;
    const keyRight = split - gap / 2;
    const valueLeft = split + gap / 2;
    const valueRight = width - margin;
    ctx.save();
    ctx.strokeStyle = this.outline_color;
    ctx.fillStyle = this.background_color;
    for (const [left, right] of [
      [margin, keyRight],
      [valueLeft, valueRight],
    ]) {
      ctx.beginPath();
      ctx.roundRect(left, y, right - left, height, [height * 0.5]);
      ctx.fill();
      if (!this.computedDisabled) ctx.stroke();
    }
    ctx.restore();
    if (!showText) return;
    const tipX = margin + arrowMargin;
    const innerX = tipX + arrowWidth;
    const middle = y + height / 2;
    const half = arrowWidth / 2 - 1;
    ctx.save();
    ctx.strokeStyle = this.text_color;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(tipX + 1, middle - half);
    ctx.lineTo(innerX - 1, middle + half);
    ctx.moveTo(innerX - 1, middle - half);
    ctx.lineTo(tipX + 1, middle + half);
    ctx.stroke();
    ctx.restore();
    const value = String(this.value);
    for (const [text, placeholder, left, right] of [
      [this.label ?? "", "key", innerX + arrowMargin, keyRight - height / 2],
      [value, "value", valueLeft + height / 2, valueRight - height / 2],
    ] as const) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(left, y, right - left, height);
      ctx.clip();
      ctx.fillStyle = text ? this.text_color : this.secondary_text_color;
      ctx.textAlign = "left";
      ctx.textBaseline = "middle";
      ctx.fillText(text || placeholder, left, middle);
      ctx.restore();
    }
  }

  override onClick(options: Parameters<TextWidget["onClick"]>[0]) {
    const { e, node, canvas } = options;
    const x = e.canvasX - node.pos[0];
    if (x < 40) {
      node.removeWidget(this);
      node.setSize([node.size[0], node.computeSize()[1]]);
      node.setDirtyCanvas(true, true);
      return;
    }
    if (x > (this.width || node.size[0]) / 2) return super.onClick(options);
    canvas.prompt(
      "Key",
      this.label ?? "",
      (next: string | null) => {
        if (next === null) return;
        this.label = next.trim();
        node.setDirtyCanvas(true, true);
      },
      e,
    );
  }
}

const CUSTOM_MODEL = "custom…";

class AgentHarnessNode extends LGraphNode {
  static override title = "Agent Harness";

  // The model combo holds this array, so filling it in place updates its choices
  models = ["default"];

  constructor(title = AgentHarnessNode.title) {
    super(title);
    this.addOutput("response", "text");
    this.serialize_widgets = true;
    this.addWidget("text", "title", "", null);
    this.addWidget("text", "prompt", "", null);
    addDivider(this, "configuration");
    this.fillModels(harnessNames[0]);
    this.addWidget(
      "combo",
      "harness",
      harnessNames[0] ?? "",
      (value) => {
        this.fillModels(value);
        this.setWidgetValue("model", "default");
      },
      { values: harnessNames },
    );
    const model = this.addWidget("combo", "model", "default", null, {
      values: this.models,
    });
    // Choosing the custom entry asks for a model name instead of selecting the entry itself
    if (model instanceof ComboWidget) {
      const setValue = model.setValue.bind(model);
      model.setValue = (value, options) => {
        if (value !== CUSTOM_MODEL) return setValue(value, options);
        const name = prompt("Model")?.trim();
        if (name) setValue(name, options);
      };
    }
    this.addWidget("combo", "thinking level", "default", null, {
      values: ["default", ...THINKING_LEVELS],
    });
    addDivider(this, "system prompt");
    this.addWidget("text", "system prompt", "", null);
    this.addWidget("toggle", "replace system prompt", false, null);
    addDivider(this, "skills");
    this.addWidget("button", "add skill", "", () =>
      this.addSkill(skillIds[0] ?? ""),
    );
    addDivider(this, "environment");
    this.addWidget("button", "add env", "", () => this.addEnv("", ""));
    // A socket tied to a field shows beside it on hover; a link into it overrides the field's value
    for (const widget of this.widgets ?? []) {
      if (widget.type === "divider" || widget.type === "button") continue;
      const type = widget.name === "prompt" ? "text,json" : "*";
      this.addInput(widget.name, type, { widget: { name: widget.name } });
    }
    this.setSize([320, this.computeSize()[1]]);
  }

  fillModels(harnessName: unknown) {
    const selected = harnesses.find((h) => h.name === harnessName);
    this.models.splice(
      1,
      this.models.length,
      ...(selected?.models.map((m) => modelValue(selected, m)) ?? []),
      CUSTOM_MODEL,
    );
  }

  // An ID with no saved skill shows as itself
  addSkill(id: string) {
    const widget = this.addWidget("combo", "skill", id, null, {
      values: skillIds,
    });
    const widgets = this.widgets ?? [];
    const env = widgets.findIndex((w) => w.name === "environment divider");
    if (env !== -1) widgets.splice(env, 0, ...widgets.splice(-1));
    // The left arrow becomes a cross that removes the skill instead of stepping back a choice
    if (widget instanceof ComboWidget) {
      Object.defineProperty(widget, "_displayValue", {
        get: () =>
          skillNamesById.get(String(widget.value)) ?? String(widget.value),
      });
      const onClick = widget.onClick.bind(widget);
      widget.onClick = (options) => {
        const x = options.e.canvasX - options.node.pos[0];
        const width = widget.width || options.node.size[0];
        if (x < 40 || x > width - 40) return onClick(options);
        const items: IContextMenuValue[] = skillIds.map((skillId) => ({
          content: skillNamesById.get(skillId) ?? skillId,
          callback: () => widget.setValue(skillId, options),
        }));
        new ContextMenu(items, {
          event: options.e,
          className: "dark",
          scale: Math.max(1, options.canvas.ds.scale),
        });
      };
      widget.drawArrowButtons = (ctx, width) => {
        const { arrowMargin, arrowWidth, margin } = BaseWidget;
        const { height, y } = widget;
        const tipX = margin + arrowMargin;
        const innerX = tipX + arrowWidth;
        const middle = y + height / 2;
        const half = arrowWidth / 2 - 1;
        ctx.save();
        ctx.strokeStyle = widget.text_color;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(tipX + 1, middle - half);
        ctx.lineTo(innerX - 1, middle + half);
        ctx.moveTo(innerX - 1, middle - half);
        ctx.lineTo(tipX + 1, middle + half);
        ctx.stroke();
        ctx.restore();
        ctx.fillStyle = widget.canIncrement()
          ? widget.text_color
          : widget.disabledTextColor;
        ctx.beginPath();
        ctx.moveTo(width - innerX, y + 5);
        ctx.lineTo(width - tipX, middle);
        ctx.lineTo(width - innerX, y + height - 5);
        ctx.fill();
      };
      widget.decrementValue = () => {
        this.removeWidget(widget);
        this.setSize([this.size[0], this.computeSize()[1]]);
        this.setDirtyCanvas(true, true);
      };
    }
    this.setSize([this.size[0], this.computeSize()[1]]);
    this.setDirtyCanvas(true, true);
  }

  addEnv(key: string, value: string) {
    const widget = new EnvWidget(
      { type: "text", name: "env key", value, options: {}, y: 0 },
      this,
    );
    widget.label = key;
    this.addCustomWidget(widget);
    this.setSize([this.size[0], this.computeSize()[1]]);
    this.setDirtyCanvas(true, true);
  }

  widgetValue(name: string): string | null {
    const value = this.widgets?.find((w) => w.name === name)?.value;
    return typeof value === "string" && value !== "" ? value : null;
  }

  setWidgetValue(name: string, value: string) {
    const widget = this.widgets?.find((w) => w.name === name);
    if (widget) widget.value = value;
  }

  fields(): Record<
    string,
    string | string[] | Record<string, string> | boolean | null
  > {
    const combo = (name: string) => {
      const value = this.widgetValue(name);
      return value === "default" ? null : value;
    };
    const ids: string[] = [];
    for (const widget of this.widgets ?? []) {
      if (widget.name !== "skill" || typeof widget.value !== "string") continue;
      if (widget.value === "") continue;
      ids.push(widget.value);
    }
    const env: Record<string, string> = {};
    for (const widget of this.widgets ?? []) {
      if (widget.name !== "env key" || !widget.label) continue;
      env[widget.label] = String(widget.value);
    }
    return {
      title: this.widgetValue("title"),
      harness: this.widgetValue("harness"),
      model: combo("model"),
      thinking_level: combo("thinking level"),
      system_prompt: this.widgetValue("system prompt"),
      prompt: this.widgetValue("prompt"),
      replace_system_prompt:
        this.widgets?.find((w) => w.name === "replace system prompt")?.value ===
        true,
      skills: ids,
      env,
    };
  }

  setFields(fields: Record<string, unknown>) {
    const text = (name: string) => {
      const value = fields[name];
      return typeof value === "string" ? value : undefined;
    };
    this.fillModels(text("harness"));
    this.setWidgetValue("title", text("title") ?? "");
    this.setWidgetValue("harness", text("harness") ?? "");
    this.setWidgetValue("model", text("model") ?? "default");
    this.setWidgetValue("thinking level", text("thinking_level") ?? "default");
    this.setWidgetValue("system prompt", text("system_prompt") ?? "");
    this.setWidgetValue("prompt", text("prompt") ?? "");
    const replace = this.widgets?.find(
      (w) => w.name === "replace system prompt",
    );
    if (replace) replace.value = fields.replace_system_prompt === true;
    if (Array.isArray(fields.skills)) {
      for (const id of fields.skills) {
        if (typeof id === "string") this.addSkill(id);
      }
    }
    if (fields.env && typeof fields.env === "object") {
      for (const [key, value] of Object.entries(fields.env)) {
        if (typeof value === "string") this.addEnv(key, value);
      }
    }
  }
}

const TEMPERATURES = Array.from({ length: 21 }, (_, i) => (i / 10).toFixed(1));

class ModelApiNode extends LGraphNode {
  static override title = "Model API";

  constructor(title = ModelApiNode.title) {
    super(title);
    this.addOutput("response", "text");
    this.serialize_widgets = true;
    this.addWidget("text", "prompt", "", null);
    addDivider(this, "configuration");
    this.addWidget("combo", "api", modelApiNames[0] ?? "", null, {
      values: modelApiNames,
    });
    this.addWidget("text", "model", "", null);
    this.addWidget("combo", "thinking level", "off", null, {
      values: ["off", "low", "medium", "high"],
    });
    this.addWidget("number", "max output tokens", 4096, null, {
      min: 1,
      step2: 1,
      precision: 0,
    });
    this.addWidget("combo", "temperature", "default", null, {
      values: ["default", ...TEMPERATURES],
    });
    addDivider(this, "system prompt");
    this.addWidget("text", "system prompt", "", null);
    for (const name of ["prompt", "system prompt"]) {
      const type = name === "prompt" ? "text,json" : "*";
      this.addInput(name, type, { widget: { name } });
    }
    this.setSize([320, this.computeSize()[1]]);
  }

  widgetValue(name: string): unknown {
    return this.widgets?.find((w) => w.name === name)?.value;
  }

  fields(): Record<string, string | number | null> {
    const text = (name: string) => {
      const value = this.widgetValue(name);
      return typeof value === "string" && value !== "" ? value : null;
    };
    const tokens = this.widgetValue("max output tokens");
    const temperature = text("temperature");
    return {
      prompt: text("prompt"),
      api: text("api"),
      model: text("model"),
      thinking_level: text("thinking level"),
      max_output_tokens: typeof tokens === "number" ? tokens : null,
      temperature:
        temperature === null || temperature === "default"
          ? null
          : Number(temperature),
      system_prompt: text("system prompt"),
    };
  }

  setFields(fields: Record<string, unknown>) {
    const set = (name: string, value: unknown, fallback: string | number) => {
      const widget = this.widgets?.find((w) => w.name === name);
      if (!widget) return;
      widget.value =
        typeof value === "string" || typeof value === "number"
          ? value
          : fallback;
    };
    set("prompt", fields.prompt, "");
    set("api", fields.api, "");
    set("model", fields.model, "");
    set("thinking level", fields.thinking_level, "off");
    set("max output tokens", fields.max_output_tokens, 4096);
    set(
      "temperature",
      typeof fields.temperature === "number"
        ? fields.temperature.toFixed(1)
        : null,
      "default",
    );
    set("system prompt", fields.system_prompt, "");
  }
}

const TEXTAREA_MARGIN = 10;

// A canvas widget can't hold multiline editable text, so a textarea is laid over the node each frame
class TextareaNode extends LGraphNode {
  textarea = document.createElement("textarea");

  constructor(title: string) {
    super(title);
    this.serialize_widgets = true;
    const textarea = this.textarea;
    textarea.className = "workflow-graph-textarea";
    textarea.placeholder = "text";
    textarea.spellcheck = false;
    const widget = this.addCustomWidget({
      type: "textarea",
      name: "text",
      options: {},
      y: 0,
      computedHeight: 60,
      get value() {
        return textarea.value;
      },
      set value(value: string | number | boolean | object | undefined) {
        textarea.value = String(value ?? "");
      },
      computeLayoutSize: () => ({ minHeight: 30, minWidth: 100 }),
      draw: (
        ctx: CanvasRenderingContext2D,
        _node: LGraphNode,
        width: number,
        y: number,
      ) => {
        const canvas = ctx.canvas;
        if (!(canvas instanceof HTMLCanvasElement) || canvas.width === 0)
          return;
        if (!textarea.isConnected) canvas.parentElement?.append(textarea);
        // The context transform is in backing-store pixels; the textarea is placed in CSS pixels
        const ratio = canvas.clientWidth / canvas.width;
        // The offset into the node goes in the matrix, as `left` and `top` would not scale with zoom
        const t = ctx.getTransform().translate(TEXTAREA_MARGIN, y);
        textarea.style.transform = `matrix(${t.a * ratio}, 0, 0, ${t.d * ratio}, ${t.e * ratio}, ${t.f * ratio})`;
        textarea.style.left = "0";
        textarea.style.top = "0";
        textarea.style.width = `${width - TEXTAREA_MARGIN * 2}px`;
        textarea.style.height = `${(widget.computedHeight ?? 60) - TEXTAREA_MARGIN}px`;
        textarea.style.display = "";
      },
    });
  }

  override onRemoved() {
    this.textarea.remove();
  }
}

class TextNode extends TextareaNode {
  static override title = "Text";

  constructor(title = TextNode.title) {
    super(title);
    this.addOutput("text", "*");
    this.setSize([320, 180]);
  }
}

const TYPESCRIPT_SIMPLE_TEMPLATE = `export default function(input: unknown) {
  console.log(input)
  return "Hello World"
}`;

class TypeScriptSimpleNode extends TextareaNode {
  static override title = "TypeScript (Simple)";

  constructor(title = TypeScriptSimpleNode.title) {
    super(title);
    this.textarea.value = TYPESCRIPT_SIMPLE_TEMPLATE;
    this.addInput("input", "*");
    this.addOutput("output", "*");
    this.setSize([320, 180]);
  }
}

const TYPESCRIPT_TEMPLATE = `export default function(input: unknown) {
  if (input && typeof input === "object" && "body" in input) {
    const body = input.body;
    if (body && typeof body === "object" && "text" in body) {
      const text = body.text;
      if (text === "Hello") {
        return { a: "World" };
      }
      if (text === "World") {
        return { b: "Hello" };
      }
    }
  }
  return null; // Skip
}`;

/** a, b, …, z, aa, ab, … for 0, 1, …, 25, 26, 27, … */
function letterName(index: number): string {
  let name = "";
  for (let n = index + 1; n > 0; n = Math.floor((n - 1) / 26)) {
    name = String.fromCharCode(97 + ((n - 1) % 26)) + name;
  }
  return name;
}

class TypeScriptNode extends TextareaNode {
  static override title = "TypeScript";

  constructor(title = TypeScriptNode.title) {
    super(title);
    this.textarea.value = TYPESCRIPT_TEMPLATE;
    this.addInput("input", "*");
    this.addOutput("a", "*");
    this.addOutput("b", "*");
    this.setSize([320, 260]);
  }

  askOutputName(current: string): string | undefined {
    const name = prompt("Output name", current)?.trim();
    if (!name || name === current) return undefined;
    if (this.outputs.some((output) => output.name === name)) {
      alert(`There is already an output named "${name}"`);
      return undefined;
    }
    return name;
  }

  renameOutput(output: INodeOutputSlot) {
    const name = this.askOutputName(output.name);
    if (name) {
      output.name = name;
      this.setDirtyCanvas(true, true);
    }
  }

  setOutputs(names: unknown) {
    if (!Array.isArray(names) || names.length === 0) return;
    while (this.outputs.length > 0) this.removeOutput(0);
    for (const name of names) {
      if (typeof name === "string") this.addOutput(name, "*");
    }
  }

  override getExtraMenuOptions(): IContextMenuValue[] {
    const options: IContextMenuValue[] = [
      {
        content: "Add Output",
        callback: () => {
          let index = this.outputs.length;
          while (this.outputs.some((o) => o.name === letterName(index))) {
            index++;
          }
          this.addOutput(letterName(index), "*");
        },
      },
      {
        content: "Rename Output",
        has_submenu: true,
        submenu: {
          options: this.outputs.map((output) => ({
            content: output.name,
            callback: () => this.renameOutput(output),
          })),
        },
      },
    ];
    if (this.outputs.length > 1) {
      options.push({
        content: "Remove Output",
        has_submenu: true,
        submenu: {
          options: this.outputs.map((output, index) => ({
            content: output.name,
            callback: () => this.removeOutput(index),
          })),
        },
      });
    }
    return options;
  }

  // Links are saved by output name, so renaming sets the name rather than litegraph's display label
  override getSlotMenuOptions(slot: IFoundSlot): IContextMenuValue[] {
    const options: IContextMenuValue[] = [];
    if (slot.output?.links?.length || slot.input?.link != null) {
      options.push({ content: "Disconnect Links", slot });
    }
    const output = slot.output;
    if (output) {
      options.push({
        content: "Rename Output",
        callback: () => this.renameOutput(output),
      });
      if (this.outputs.length > 1) {
        options.push({ content: "Remove Slot", slot });
      }
    }
    return options;
  }
}

class HandlebarsTextNode extends TextareaNode {
  static override title = "Text (Handlebars)";

  constructor(title = HandlebarsTextNode.title) {
    super(title);
    this.addInput("input", "text,json");
    this.addOutput("output", "text");
    this.setSize([320, 180]);
  }
}

class DebugLogNode extends LGraphNode {
  static override title = "Log";
  static title_mode = TitleMode.NO_TITLE;

  constructor(title = DebugLogNode.title) {
    super(title);
    const label = "Log";
    this.addInput("input", "*", { label });
    const ctx = document.createElement("canvas").getContext("2d");
    if (ctx) ctx.font = this.innerFontStyle;
    const labelWidth = ctx?.measureText(label).width ?? 20;
    // Litegraph puts the input dot's centre half a slot in and 0.7 of a slot down, and starts its
    // label a full slot in, so these sizes leave the same space on each side as before the dot
    const slot = LiteGraph.NODE_SLOT_HEIGHT;
    this.setSize([slot + labelWidth + slot / 2, slot * 1.4]);
    this.resizable = false;
  }

  // Litegraph's unpin makes a node resizable again
  override pin(v?: boolean) {
    super.pin(v);
    this.resizable = false;
  }
}

// Links are saved by slot name, so names stay and a blank label hides them; litegraph shows the
// name when the label is empty
const HIDDEN_LABEL = { label: " " };

class MergeNode extends LGraphNode {
  static override title = "Merge";
  static title_mode = TitleMode.NO_TITLE;

  constructor(title = MergeNode.title) {
    super(title);
    this.addInput("a", "*", HIDDEN_LABEL);
    this.addOutput("output", "*", HIDDEN_LABEL);
    this.setSize(this.computeSize());
  }

  // Litegraph's own size has a minimum width and room for a title, neither of which Merge shows
  override computeSize(): [number, number] {
    const slot = LiteGraph.NODE_SLOT_HEIGHT;
    // Same space below the last dot as above the first
    return [slot * 3, slot * (this.inputs.length + 0.4)];
  }

  setInputs(names: unknown) {
    if (!Array.isArray(names) || names.length === 0) return;
    while (this.inputs.length > 0) this.removeInput(0);
    for (const name of names) {
      if (typeof name === "string") this.addInput(name, "*", HIDDEN_LABEL);
    }
    this.setSize(this.computeSize());
  }

  /** Keeps the connected inputs followed by exactly one free input. */
  fitInputs() {
    for (let index = this.inputs.length - 2; index >= 0; index--) {
      if (this.inputs[index]?.link == null) this.removeInput(index);
    }
    const last = this.inputs.at(-1);
    if (!last || last.link != null) {
      let index = this.inputs.length;
      while (this.inputs.some((i) => i.name === letterName(index))) {
        index++;
      }
      this.addInput(letterName(index), "*", HIDDEN_LABEL);
    }
    this.setSize(this.computeSize());
  }

  // Deferred because litegraph still uses the slot index after replacing an input's link,
  // and skipped once the node has left the graph since removing a slot needs it
  override onConnectInput(
    target: number,
    _type: unknown,
    _output: unknown,
    node: { id: unknown },
    slot: number,
  ): boolean {
    return !this.inputs.some((input, index) => {
      const link =
        input.link == null ? undefined : this.graph?.links.get(input.link);
      return (
        index !== target &&
        link?.origin_id === node.id &&
        link?.origin_slot === slot
      );
    });
  }

  override onConnectionsChange(type: ISlotType) {
    if (type !== LiteGraph.INPUT) return;
    queueMicrotask(() => {
      if (this.graph) this.fitInputs();
    });
  }

  // Replaces litegraph's slot menu, whose rename and remove would undo the hidden labels and
  // the automatic inputs
  override getSlotMenuOptions(slot: IFoundSlot): IContextMenuValue[] {
    if (slot.output?.links?.length || slot.input?.link != null) {
      return [{ content: "Disconnect Links", slot }];
    }
    return [];
  }
}

class LoopNode extends LGraphNode {
  static override title = "Loop";

  constructor(title = LoopNode.title) {
    super(title);
    this.addInput("input", "*");
    this.addOutput("output", "*");
    this.addOutput("break", "*");
    this.serialize_widgets = true;
    this.addWidget("number", "iterations", 1, null, {
      min: 0,
      step2: 1,
      precision: 0,
    });
  }
}

class OrDefaultNode extends LGraphNode {
  static override title = "Or Default";

  constructor(title = OrDefaultNode.title) {
    super(title);
    this.addInput("input", "*");
    this.addOutput("output", "*");
    this.serialize_widgets = true;
    this.addWidget("text", "text", "", null);
    this.setSize([240, this.computeSize()[1]]);
  }
}

class StartWorkflowNode extends LGraphNode {
  static override title = "Start Workflow";

  constructor(title = StartWorkflowNode.title) {
    super(title);
    this.addInput("body", "text,json");
    this.serialize_widgets = true;
    this.addWidget("text", "name", "", null);
    this.setSize([240, this.computeSize()[1]]);
  }
}

// Saved node types, and the litegraph types that are also their place in the add-node menu
const NODE_TYPES = {
  trigger_webhook: "Triggers/Webhook",
  trigger_cron: "Triggers/Cron",
  trigger_debug: "Triggers/Trigger (Debug)",
  trigger_programmatic: "Triggers/Trigger (Programmatic)",
  hook_on_finish: "Hooks/OnFinish",
  hook_on_error: "Hooks/OnError",
  text: "Inputs/Text",
  typescript_simple: "Processing/TypeScript (Simple)",
  typescript: "Processing/TypeScript",
  text_handlebars: "Processing/Text (Handlebars)",
  merge: "Processing/Merge",
  loop: "Processing/Loop",
  or_default: "Processing/Or Default",
  agent_harness: "Agents/Agent Harness",
  model_api: "Agents/Model API",
  start_workflow: "Workflows/Start Workflow",
  debug_log: "Debug/Log",
};
const SAVED_TYPES = new Map(
  Object.entries(NODE_TYPES).map(([saved, litegraph]) => [litegraph, saved]),
);

LiteGraph.registerNodeType(NODE_TYPES.trigger_webhook, WebhookTriggerNode);
LiteGraph.registerNodeType(NODE_TYPES.trigger_cron, CronTriggerNode);
LiteGraph.registerNodeType(NODE_TYPES.trigger_debug, DebugTriggerNode);
LiteGraph.registerNodeType(
  NODE_TYPES.trigger_programmatic,
  ProgrammaticTriggerNode,
);
LiteGraph.registerNodeType(NODE_TYPES.hook_on_finish, OnFinishHookNode);
LiteGraph.registerNodeType(NODE_TYPES.hook_on_error, OnErrorHookNode);
LiteGraph.registerNodeType(NODE_TYPES.text, TextNode);
LiteGraph.registerNodeType(NODE_TYPES.typescript_simple, TypeScriptSimpleNode);
LiteGraph.registerNodeType(NODE_TYPES.typescript, TypeScriptNode);
LiteGraph.registerNodeType(NODE_TYPES.text_handlebars, HandlebarsTextNode);
LiteGraph.registerNodeType(NODE_TYPES.merge, MergeNode);
LiteGraph.registerNodeType(NODE_TYPES.loop, LoopNode);
LiteGraph.registerNodeType(NODE_TYPES.or_default, OrDefaultNode);
LiteGraph.registerNodeType(NODE_TYPES.agent_harness, AgentHarnessNode);
LiteGraph.registerNodeType(NODE_TYPES.model_api, ModelApiNode);
LiteGraph.registerNodeType(NODE_TYPES.start_workflow, StartWorkflowNode);
LiteGraph.registerNodeType(NODE_TYPES.debug_log, DebugLogNode);

// Dropping a link on empty space opens a menu to add a node connected to it
LiteGraph.release_link_on_empty_shows_menu = true;

LGraphCanvas.link_type_colors.json = "#FFD500";

// Labels as litegraph 0.17.2 spells them
const HIDDEN_NODE_MENU_ITEMS = new Set([
  "Inputs",
  "Outputs",
  "Convert to Subgraph 🆕",
  "Properties",
  "Properties Panel",
  "Mode",
  "Resize",
  "Shapes",
]);

function load(graph: LGraph, content: WorkflowGraphContent) {
  const nodes = new Map<number, LGraphNode>();
  for (const saved of content.nodes) {
    const litegraph = Object.hasOwn(NODE_TYPES, saved.type)
      ? NODE_TYPES[saved.type as keyof typeof NODE_TYPES]
      : undefined;
    const node = litegraph && LiteGraph.createNode(litegraph);
    if (!node) {
      console.error(
        `Unable to show node ${saved.id} of unknown type ${saved.type}`,
      );
      continue;
    }
    if (node instanceof AgentHarnessNode || node instanceof ModelApiNode) {
      node.setFields(saved.fields);
    } else {
      for (const widget of node.widgets ?? []) {
        const value = saved.fields[widget.name];
        if (
          typeof value === "string" ||
          typeof value === "number" ||
          typeof value === "boolean"
        ) {
          widget.value = value;
        }
      }
    }
    // Kept so ids reported by the server, such as a running node's, refer to this node
    node.id = saved.id;
    if (saved.name) node.title = saved.name;
    if (saved.color) node.color = saved.color;
    if (saved.bgcolor) node.bgcolor = saved.bgcolor;
    if (saved.collapsed) node.flags.collapsed = true;
    // Removing a slot reaches for the node's graph, so slots are set once it has one
    graph.add(node);
    if (node instanceof TypeScriptNode) {
      node.setOutputs(saved.fields.outputs);
    }
    if (node instanceof MergeNode) {
      node.setInputs(saved.fields.inputs);
    }
    if (
      node instanceof CronTriggerNode &&
      typeof saved.fields.schedule === "string"
    ) {
      node.schedule = saved.fields.schedule;
    }
    if (node instanceof TriggerNode) {
      node.enabled = saved.fields.enabled !== false;
    }
    node.pos = saved.position;
    // Log and Merge size to their content, which also shrinks ones saved when they were larger
    if (
      saved.size &&
      !(node instanceof DebugLogNode || node instanceof MergeNode)
    ) {
      node.setSize([
        saved.size[0],
        Math.max(saved.size[1], node.computeSize()[1]),
      ]);
    }
    nodes.set(saved.id, node);
  }
  for (const link of content.links) {
    const target = nodes.get(link.to_node);
    if (target) {
      nodes
        .get(link.from_node)
        ?.connect(link.from_output, target, link.to_input);
    }
  }
  for (const node of nodes.values()) {
    if (node instanceof MergeNode) node.fitInputs();
  }
}

function read(graph: LGraph): WorkflowGraphContent {
  const nodes: WorkflowNode[] = [];
  for (const node of graph.nodes) {
    const type = node.type && SAVED_TYPES.get(node.type);
    if (!type) {
      throw new Error(`${node.title} has no saved type`);
    }
    const fields: Record<string, unknown> = {};
    if (node instanceof AgentHarnessNode || node instanceof ModelApiNode) {
      Object.assign(fields, node.fields());
    } else {
      for (const widget of node.widgets ?? []) {
        fields[widget.name] = widget.value;
      }
    }
    if (node instanceof TypeScriptNode) {
      fields.outputs = node.outputs.map((output) => output.name);
    }
    if (node instanceof MergeNode) {
      fields.inputs = node.inputs.map((input) => input.name);
    }
    if (node instanceof CronTriggerNode) {
      fields.schedule = node.schedule;
    }
    if (node instanceof TriggerNode) {
      fields.enabled = node.enabled;
    }
    const defaultTitle = (node.constructor as typeof LGraphNode).title;
    nodes.push({
      type,
      id: Number(node.id),
      name: node.title !== defaultTitle ? node.title : undefined,
      position: [node.pos[0], node.pos[1]],
      size: [node.size[0], node.size[1]],
      color: node.color,
      bgcolor: node.bgcolor,
      collapsed: node.flags.collapsed || undefined,
      fields,
    });
  }
  const links: WorkflowLink[] = [];
  for (const link of graph.links.values()) {
    const output = graph.getNodeById(link.origin_id)?.outputs[link.origin_slot];
    const input = graph.getNodeById(link.target_id)?.inputs[link.target_slot];
    if (output && input) {
      links.push({
        from_node: Number(link.origin_id),
        from_output: output.name,
        to_node: Number(link.target_id),
        to_input: input.name,
      });
    }
  }
  return { nodes, links };
}

const SNAP_TO_GRID_KEY = "workflow-snap-to-grid";

const ACTIVE_OUTLINE = { color: "#e53935", lineWidth: 4, padding: 8 };

/**
 * Litegraph node editor filling its container, showing `initial` or else an empty graph, with the
 * nodes whose ids are in `active` outlined in red.
 * Sets `reader` to a function returning the graph as it is now, and `titles` to one returning a
 * node's title by id. With `readOnly` the graph can be panned and zoomed but not edited. Calls
 * `onLoad` once its nodes are added, and `onWebhookTriggers` with the webhook trigger nodes,
 * `onCronTriggers` with the cron trigger nodes, and `onDebugTriggers` with the debug and
 * programmatic trigger nodes, in the order they were added, once loaded and whenever the graph changes. Sets `triggerField` to a function that sets a trigger node's
 * `enabled`, or a cron trigger node's `schedule`, and reports the triggers again.
 */
export function WorkflowGraph({
  initial,
  active,
  readOnly,
  onLoad,
  onWebhookTriggers,
  onCronTriggers,
  onDebugTriggers,
  triggerField,
  reader,
  titles,
}: {
  initial?: WorkflowGraphContent;
  active?: ReadonlySet<number>;
  readOnly?: boolean;
  onLoad?: () => void;
  onWebhookTriggers?: (triggers: WebhookTrigger[]) => void;
  onCronTriggers?: (triggers: CronTrigger[]) => void;
  onDebugTriggers?: (triggers: DebugTrigger[]) => void;
  triggerField?: RefObject<
    | ((id: number, field: { schedule?: string; enabled?: boolean }) => void)
    | undefined
  >;
  reader?: RefObject<(() => WorkflowGraphContent) | undefined>;
  titles?: RefObject<((id: number) => string | undefined) | undefined>;
}) {
  const container = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const graphCanvasRef = useRef<LGraphCanvas>(undefined);
  const activeRef = useRef(active);
  activeRef.current = active;
  const onWebhookTriggersRef = useRef(onWebhookTriggers);
  onWebhookTriggersRef.current = onWebhookTriggers;
  const onCronTriggersRef = useRef(onCronTriggers);
  onCronTriggersRef.current = onCronTriggers;
  const onDebugTriggersRef = useRef(onDebugTriggers);
  onDebugTriggersRef.current = onDebugTriggers;

  const [snapToGrid, setSnapToGrid] = useState(
    () => localStorage.getItem(SNAP_TO_GRID_KEY) === "true",
  );

  useEffect(() => {
    LiteGraph.alwaysSnapToGrid = snapToGrid;
    localStorage.setItem(SNAP_TO_GRID_KEY, String(snapToGrid));
  }, [snapToGrid]);

  useEffect(() => graphCanvasRef.current?.setDirty(true), [active]);

  useEffect(() => {
    if (!container.current || !canvas.current) return;
    const graph = new LGraph();
    const graphCanvas = new LGraphCanvas(canvas.current, graph);
    graphCanvas.render_canvas_border = false;
    graphCanvas.read_only = readOnly ?? false;
    // litegraph's key handling ignores read_only, and releasing Space clears it
    const onKey = graphCanvas._key_callback;
    if (readOnly && onKey) {
      canvas.current.removeEventListener("keydown", onKey, true);
      document.removeEventListener("keyup", onKey, true);
    }
    graphCanvasRef.current = graphCanvas;
    // Draws a disabled trigger as ComfyUI draws a bypassed node: a magenta body, mostly transparent
    const drawNode = graphCanvas.drawNode.bind(graphCanvas);
    graphCanvas.drawNode = (node, ctx) => {
      if (!(node instanceof TriggerNode) || node.enabled) {
        return drawNode(node, ctx);
      }
      const { bgcolor } = node;
      const alpha = graphCanvas.editor_alpha;
      node.bgcolor = "#FF00FF";
      graphCanvas.editor_alpha = 0.2;
      try {
        return drawNode(node, ctx);
      } finally {
        node.bgcolor = bgcolor;
        graphCanvas.editor_alpha = alpha;
      }
    };
    const outlineWhenActive = (node: LGraphNode) => {
      node.strokeStyles.active = () =>
        activeRef.current?.has(Number(node.id)) ? ACTIVE_OUTLINE : undefined;
    };
    const getNodeMenuOptions = graphCanvas.getNodeMenuOptions.bind(graphCanvas);
    graphCanvas.getNodeMenuOptions = (node) => {
      const options: ReturnType<typeof getNodeMenuOptions> = [];
      for (const option of getNodeMenuOptions(node)) {
        // null is a separator; drop ones left leading or doubled up by the removals
        const skip =
          option === null
            ? options.length === 0 || options.at(-1) === null
            : HIDDEN_NODE_MENU_ITEMS.has(option.content ?? "");
        if (!skip) options.push(option);
      }
      return options;
    };
    if (reader) reader.current = () => read(graph);
    if (titles) titles.current = (id) => graph.getNodeById(id)?.title;
    // Hidden before each frame; drawing a Text node shows its textarea again, so ones that are
    // collapsed or off screen stay hidden
    const textareas = container.current.getElementsByClassName(
      "workflow-graph-textarea",
    );
    graphCanvas.onRender = () => {
      for (const textarea of textareas) {
        if (textarea instanceof HTMLElement) textarea.style.display = "none";
      }
    };

    // Nodes are added once harnesses load, so a loaded Agent Harness node can list its harness's models
    Promise.all([
      listHarnesses()
        .then((loaded) => {
          harnesses = loaded;
          harnessNames.splice(
            0,
            harnessNames.length,
            ...loaded.map((h) => h.name),
          );
        })
        .catch((e: Error) => console.error("Unable to load harnesses", e)),
      listModelApis()
        .then((loaded) => {
          modelApiNames.splice(
            0,
            modelApiNames.length,
            ...loaded.map((a) => a.name),
          );
        })
        .catch((e: Error) => console.error("Unable to load model APIs", e)),
      listSkills()
        .then((loaded) => {
          skillIds.splice(0, skillIds.length, ...loaded.map((s) => s.id));
          skillNamesById.clear();
          for (const s of loaded) skillNamesById.set(s.id, s.name);
        })
        .catch((e: Error) => console.error("Unable to load skills", e)),
    ]).finally(() => {
      if (initial) {
        load(graph, initial);
        if (readOnly) {
          for (const node of graph.nodes) {
            if (node instanceof TextareaNode) node.textarea.readOnly = true;
          }
        }
      }
      // Titles change without adding or removing a node, so every change re-reports them
      const reportWebhookTriggers = () =>
        onWebhookTriggersRef.current?.(
          graph.nodes
            .filter((node) => node instanceof WebhookTriggerNode)
            .map((node) => ({
              id: Number(node.id),
              title: node.title,
              enabled: node.enabled,
            })),
        );
      const reportCronTriggers = () =>
        onCronTriggersRef.current?.(
          graph.nodes
            .filter((node) => node instanceof CronTriggerNode)
            .map((node) => ({
              id: Number(node.id),
              title: node.title,
              schedule: node.schedule,
              enabled: node.enabled,
            })),
        );
      const reportDebugTriggers = () =>
        onDebugTriggersRef.current?.(
          graph.nodes
            .filter(
              (node) =>
                node instanceof DebugTriggerNode ||
                node instanceof ProgrammaticTriggerNode,
            )
            .map((node) => ({ id: Number(node.id), title: node.title })),
        );
      const reportTriggers = () => {
        reportWebhookTriggers();
        reportCronTriggers();
        reportDebugTriggers();
      };
      reportTriggers();
      graph.nodes.forEach(outlineWhenActive);
      graph.onNodeAdded = (node) => {
        outlineWhenActive(node);
        reportTriggers();
      };
      graph.onNodeRemoved = () => {
        reportTriggers();
      };
      graph.onAfterChange = () => {
        reportTriggers();
      };
      if (triggerField) {
        triggerField.current = (id, { schedule, enabled }) => {
          const node = graph.getNodeById(id);
          if (!(node instanceof TriggerNode)) return;
          if (enabled !== undefined) node.enabled = enabled;
          if (schedule !== undefined && node instanceof CronTriggerNode) {
            node.schedule = schedule;
          }
          reportTriggers();
          graphCanvas.setDirty(true);
        };
      }
      onLoad?.();
    });

    // litegraph scales its background by devicePixelRatio but leaves scaling the nodes to the
    // context's transform, so the backing store is that many times the CSS size and the context is
    // scaled to match. Resizing resets the transform, and setTransform is safe to repeat.
    const element = canvas.current;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) {
        const { width, height } = entry.contentRect;
        const ratio = window.devicePixelRatio;
        element.style.width = `${width}px`;
        element.style.height = `${height}px`;
        graphCanvas.resize(
          Math.round(width * ratio),
          Math.round(height * ratio),
        );
        graphCanvas.ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
        // Resizing clears the canvas after this frame's render loop has run, so it would paint
        // blank until the next frame
        graphCanvas.draw(true, true);
      }
    });
    observer.observe(container.current);
    graph.start();

    return () => {
      if (reader) reader.current = undefined;
      if (titles) titles.current = undefined;
      graphCanvasRef.current = undefined;
      observer.disconnect();
      graph.stop();
      graphCanvas.stopRendering();
      graphCanvas.unbindEvents();
    };
  }, []);

  return (
    <div ref={container} class="workflow-graph">
      {/* Focusable so litegraph's key handling (e.g. Delete) receives key events */}
      <canvas ref={canvas} tabIndex={0} />
      {!readOnly && (
        <div class="workflow-graph-toolbar">
          <button
            type="button"
            title="Snap to grid"
            aria-label="Snap to grid"
            aria-pressed={snapToGrid}
            onClick={() => setSnapToGrid(!snapToGrid)}
          >
            <GridIcon />
          </button>
        </div>
      )}
    </div>
  );
}
