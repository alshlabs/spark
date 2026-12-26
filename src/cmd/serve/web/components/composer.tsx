import { type ComponentChildren, Fragment, h } from "preact";
import { useRef } from "preact/hooks";
import { FileChip } from "./file-chip.tsx";
import { Icon } from "./icon.tsx";

export function Composer({
  value,
  placeholder,
  modelMenu,
  toolMenu,
  compact,
  disabled,
  images,
  files,
  attachError,
  readsImages,
  onAttach,
  onRemoveImage,
  onRemoveFile,
  onInput,
  onSend,
  onStop,
}: {
  value: string;
  placeholder: string;
  modelMenu: ComponentChildren;
  /** Shown beside the model if `compact`. */
  toolMenu?: ComponentChildren;
  /** The input is one row, with the model underneath. */
  compact?: boolean;
  /** The message can be written but not sent. */
  disabled?: boolean;
  /** The attached images, as data URLs. */
  images: string[];
  /** The attached text files. */
  files: Array<{ name: string }>;
  attachError: string;
  /** Whether the selected model reads images. */
  readsImages: boolean;
  onAttach: (files: File[]) => void;
  onRemoveImage: (index: number) => void;
  onRemoveFile: (index: number) => void;
  onInput: (value: string) => void;
  onSend: () => void;
  /** While a reply is streaming: replaces sending with stopping it. */
  onStop?: () => void;
}) {
  const picker = useRef<HTMLInputElement>(null);
  const unreadable = images.length > 0 && !readsImages;
  const canSend = !disabled && !onStop && !unreadable && value.trim() !== "";
  const error = unreadable
    ? "This model can't read images. Remove them or choose another model."
    : attachError;
  const model = <div className="composer-model">{modelMenu}</div>;

  return (
    <>
      <div className={"composer" + (compact ? " compact" : "")}>
        {images.length + files.length > 0 && (
          <div className="composer-attachments">
            {images.map((image, i) => (
              <div className="composer-image">
                <img src={image} alt={`Attached image ${i + 1}`} />
                <button
                  aria-label={`Remove image ${i + 1}`}
                  onClick={() => onRemoveImage(i)}
                >
                  <Icon name="close" size={10} />
                </button>
              </div>
            ))}
            {files.map((file, i) => (
              <FileChip name={file.name} onRemove={() => onRemoveFile(i)} />
            ))}
          </div>
        )}
        {error && (
          <p className="composer-error" role="alert">
            {error}
          </p>
        )}
        <textarea
          rows={1}
          placeholder={placeholder}
          aria-label="Message"
          value={value}
          onInput={(e) => onInput(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
            e.preventDefault();
            if (canSend) onSend();
          }}
          onPaste={(e) => {
            // Copied text can come with a picture of it, which not every model reads.
            const files = [...(e.clipboardData?.files ?? [])].filter(
              (file) => readsImages || !file.type.startsWith("image/"),
            );
            if (files.length === 0) return;
            e.preventDefault();
            onAttach(files);
          }}
          autofocus
        ></textarea>
        <div className="composer-row">
          <input
            ref={picker}
            type="file"
            multiple
            hidden
            onChange={(e) => {
              onAttach([...(e.currentTarget.files ?? [])]);
              e.currentTarget.value = ""; // so the same file can be picked again
            }}
          />
          <button
            className="composer-attach"
            aria-label="Attach files"
            title={
              readsImages ? "Attach images or text files" : "Attach text files"
            }
            onClick={() => picker.current?.click()}
          >
            <Icon name="plus" />
          </button>
          {!compact && model}
          <button
            className="composer-send"
            aria-label={onStop ? "Stop" : "Send"}
            disabled={!onStop && !canSend}
            onClick={onStop ?? onSend}
          >
            <Icon name={onStop ? "stop" : "arrowUp"} />
          </button>
        </div>
      </div>
      {compact && (
        <div className="composer-below">
          {toolMenu}
          {model}
        </div>
      )}
    </>
  );
}
