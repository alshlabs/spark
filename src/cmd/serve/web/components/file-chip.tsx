import { h } from "preact";
import { Icon } from "./icon.tsx";

/** An attached file, which can be removed if there is an `onRemove`. */
export function FileChip({
  name,
  onRemove,
}: {
  name: string;
  onRemove?: () => void;
}) {
  return (
    <span className="file-chip" title={name}>
      <Icon name="file" size={14} />
      <span>{name}</span>
      {onRemove && (
        <button aria-label={`Remove ${name}`} onClick={onRemove}>
          <Icon name="close" size={10} />
        </button>
      )}
    </span>
  );
}
