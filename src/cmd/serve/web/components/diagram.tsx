// Diagrams in replies: Mermaid turns the text of a `mermaid` block into SVG.
// The text is untrusted, so the SVG is only ever shown through <img>, where
// browsers run no scripts and load nothing from other addresses.
import { Fragment, h, type ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { InitializeConfig } from "mermaid";

interface Drawing {
  url: string;
  width: number;
  height: number;
}

/** `children` is shown instead if the diagram can't be drawn. */
export function Diagram({
  source,
  children,
}: {
  source: string;
  children: ComponentChildren;
}) {
  const root = useRef<HTMLElement>(null);
  const [drawing, setDrawing] = useState<Drawing | "failed">();

  useEffect(() => {
    let gone = false;
    const draw = async () => {
      try {
        const { default: mermaid } = await import("mermaid");
        if (gone) return;
        const { svg, width, height } = await mermaid.render("diagram", source, {
          ...sizeAndConfig(root.current!),
        });
        const url = `data:image/svg+xml,${encodeURIComponent(svg)}`;
        if (!gone) setDrawing({ url, width, height });
      } catch (err) {
        console.warn("diagram:", err);
        if (!gone) setDrawing("failed");
      }
    };
    void draw();
    // An image doesn't follow CSS: redraw when Spark Chat's theme changes.
    const themed = new MutationObserver(() => void draw());
    themed.observe(document.documentElement, {
      attributeFilter: ["data-scheme", "style"],
    });
    return () => {
      gone = true;
      themed.disconnect();
    };
  }, [source]);

  return (
    <figure
      // A code block has its own background.
      className={drawing === "failed" ? "diagram" : "diagram chart-card"}
      ref={root}
    >
      {!drawing && <DiagramPending />}
      {drawing === "failed" && children}
      {drawing && drawing !== "failed" && (
        <>
          <div className="diagram-image">
            <img
              src={drawing.url}
              alt="Diagram"
              // Shrinks to fit, but only while its text stays readable.
              style={{
                width: `${drawing.width}px`,
                maxWidth: `max(100%, ${drawing.width * 0.65}px)`,
                aspectRatio: `${drawing.width} / ${drawing.height}`,
              }}
            />
          </div>
          <details>
            <summary>View source</summary>
            {children}
          </details>
        </>
      )}
    </figure>
  );
}

export function DiagramPending() {
  return <div className="diagram-pending">Drawing diagram…</div>;
}

function sizeAndConfig(root: HTMLElement) {
  const css = getComputedStyle(root);
  const availableWidth = root.clientWidth - 2 * parseFloat(css.paddingLeft);
  const config: InitializeConfig = {
    theme: css.colorScheme === "light" ? "default" : "dark",
    groupTitlePosition: "auto",
    gantt: { useWidth: Math.max(availableWidth, 700) },
    // Web fonts don't load in an <img>.
    fontFamily: "system-ui, sans-serif",
    // What a diagram's own text can't change, so it stays readable here.
    secure: ["theme", "themeVariables", "themeCSS", "darkMode", "fontFamily"],
  };
  return { availableWidth, config };
}
