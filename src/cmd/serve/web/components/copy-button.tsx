import { h } from "preact";
import { useEffect, useState } from "preact/hooks";
import { Icon } from "./icon.tsx";

const SHOW_RESULT_MS = 2000;

/** Copies `text`, and shows for a moment whether that worked. */
export function CopyButton({ text }: { text: string }) {
  const [result, setResult] = useState<{ copied: boolean } | null>(null);

  useEffect(() => {
    if (!result) return;
    const timer = setTimeout(() => setResult(null), SHOW_RESULT_MS);
    return () => clearTimeout(timer);
  }, [result]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setResult({ copied: true });
    } catch {
      setResult({ copied: false });
    }
  };

  const label = !result ? "Copy" : result.copied ? "Copied" : "Unable to copy";
  const icon = !result ? "copy" : result.copied ? "check" : "close";
  return (
    <button aria-label={label} title={label} onClick={copy}>
      <Icon name={icon} size={14} />
    </button>
  );
}
