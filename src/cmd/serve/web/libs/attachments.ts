import { rx } from "./rx.ts";

/** The server's limits (docs/api.md). */
const MAX_IMAGES = 6;
const MAX_FILES = 5;
/** Of all files of a message together, as UTF-8. */
const MAX_TEXT = 200_000;
const TYPES = ["image/jpeg", "image/png", "image/webp", "image/gif"];

const MAX_BYTES = 1 << 20;
const MAX_SIDE = 2048;

const toDataUrl = (file: File) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });

/** `file` as a data URL: unchanged if it is small, else shrunk to a JPEG. */
async function readImage(file: File): Promise<string> {
  const bitmap = await createImageBitmap(file);
  try {
    const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
    if (scale === 1 && file.size <= MAX_BYTES && TYPES.includes(file.type))
      return await toDataUrl(file);
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(bitmap.width * scale));
    canvas.height = Math.max(1, Math.round(bitmap.height * scale));
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#fff"; // JPEG has no transparency
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL("image/jpeg", 0.85);
  } finally {
    bitmap.close();
  }
}

/** The text of `file`, or only its beginning if it is long; throws if it isn't plain text. */
async function readText(file: File): Promise<string> {
  // UTF-16 takes up to twice the bytes of UTF-8.
  const bytes = new Uint8Array(await file.slice(0, 2 * MAX_TEXT).arrayBuffer());
  const stream = bytes.length < file.size; // ignores a character cut in half
  let text: string;
  if (bytes[0] === 0xff && bytes[1] === 0xfe)
    text = new TextDecoder("utf-16le").decode(bytes, { stream });
  else
    try {
      text = new TextDecoder("utf-8", { fatal: true }).decode(bytes, {
        stream,
      });
    } catch {
      text = new TextDecoder("windows-1252").decode(bytes); // such as CSV from Excel
    }
  // Control characters mean a binary file, except for the colors in logs (\x1b).
  if (/[\0-\x08\x0e-\x1a]/.test(text)) throw new Error("not plain text");
  return text;
}

/**
 * The files to attach from a paste. Copied text can come with a picture of it,
 * which is left out if the model can't read images.
 */
export function pastedFiles(e: ClipboardEvent, readsImages: boolean): File[] {
  const skipImages = !readsImages && !!e.clipboardData?.getData("text/plain");
  return [...(e.clipboardData?.files ?? [])].filter(
    (file) => !skipImages || !file.type.startsWith("image/"),
  );
}

/** What is attached to a message that is being written. */
export class Attachments {
  /** As data URLs. */
  @rx accessor images: string[] = [];
  @rx accessor files: Array<{ name: string; text: string }> = [];
  /** What went wrong with the last files added. */
  @rx accessor error = "";
  /** How many `add` calls are still reading files. */
  @rx accessor reading = 0;

  async add(files: File[]) {
    this.error = "";
    this.reading++;
    try {
      for (const file of files) {
        if (!file.type.startsWith("image/")) {
          await this.#addText(file);
          continue;
        }
        if (this.images.length >= MAX_IMAGES) {
          this.error = `A message can have at most ${MAX_IMAGES} images.`;
          continue;
        }
        try {
          const image = await readImage(file);
          if (this.images.length < MAX_IMAGES)
            this.images = [...this.images, image];
        } catch {
          this.error = `Unable to read ${file.name} as an image.`;
        }
      }
    } finally {
      this.reading--;
    }
  }

  async #addText(file: File) {
    let text: string;
    try {
      text = await readText(file);
    } catch {
      this.error = `Unable to read ${file.name}: only images and plain-text files can be attached.`;
      return;
    }
    if (this.files.length >= MAX_FILES) {
      this.error = `A message can have at most ${MAX_FILES} text files.`;
      return;
    }
    const size = (value: string) => new TextEncoder().encode(value).length;
    const used = this.files.reduce((sum, other) => sum + size(other.text), 0);
    const cut = "\n[truncated]";
    const left = MAX_TEXT - used - cut.length;
    if (left <= 0) {
      this.error = `There is no room for ${file.name}: the attached files are too long.`;
      return;
    }
    const encoded = new TextEncoder().encode(text);
    if (encoded.length > left || file.size > 2 * MAX_TEXT) {
      text =
        new TextDecoder().decode(encoded.subarray(0, left), { stream: true }) +
        cut;
      this.error = `${file.name} is too long: only its beginning is attached.`;
    }
    this.files = [...this.files, { name: file.name, text }];
  }

  removeFile(index: number) {
    this.files = this.files.filter((_, i) => i !== index);
    this.error = "";
  }

  removeImage(index: number) {
    this.images = this.images.filter((_, i) => i !== index);
    this.error = "";
  }

  /** Everything attached, which no longer is afterwards. */
  take() {
    const { images, files } = this;
    this.images = [];
    this.files = [];
    this.error = "";
    return { images, files };
  }
}
