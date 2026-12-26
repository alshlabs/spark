// Charts in replies: the model writes the data as JSON in a `chart` block
// (see src/platform/chat/charts.rs), Chart.js draws it. The JSON is untrusted:
// the Chart.js config is built from checked fields, never from its objects.
import { h } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import type { ChartConfiguration, ChartDataset } from "chart.js";

const TYPES = ["bar", "line", "area", "pie", "scatter"] as const;
const MAX_SOURCE = 32_768;
const MAX_POINTS = 200;
const MAX_SERIES = 8; // the number of colors in chart.scss
const MAX_SLICES = 8;

type Value = number | null | [number, number];

export interface ChartData {
  type: (typeof TYPES)[number];
  title: string;
  unit: string;
  stacked: boolean;
  xLabel: string;
  yLabel: string;
  /** Empty for a scatter chart. */
  labels: string[];
  /** Pairs for a scatter chart; otherwise one number or null per label. */
  series: { name: string; values: Value[] }[];
}

const isNumber = (v: unknown): v is number => Number.isFinite(v);
const isPair = (v: unknown): v is [number, number] =>
  Array.isArray(v) && v.length === 2 && v.every(isNumber);
const optionalText = (v: unknown) => (typeof v === "string" ? v : "");

/** The chart in a block's JSON, or null if it breaks any rule. */
export function parseChart(source: string): ChartData | null {
  if (source.length > MAX_SOURCE) return null;
  let json: any;
  try {
    json = JSON.parse(source);
  } catch {
    return null;
  }
  const type = TYPES.find((t) => t === json?.type);
  if (!type || typeof json.title !== "string" || !json.title.trim())
    return null;

  const scatter = type === "scatter";
  const pie = type === "pie";
  const labels: unknown = scatter ? [] : json.labels;
  if (!Array.isArray(labels) || labels.length > (pie ? MAX_SLICES : MAX_POINTS))
    return null;
  if (!scatter && !labels.length) return null;
  // Years often come as numbers.
  if (!labels.every((l) => typeof l === "string" || isNumber(l))) return null;

  const { series } = json;
  if (!Array.isArray(series) || !series.length) return null;
  if (series.length > (pie ? 1 : MAX_SERIES)) return null;
  for (const s of series) {
    if (typeof s?.name !== "string" || !Array.isArray(s.values)) return null;
    const values: unknown[] = s.values;
    if (scatter) {
      if (!values.length || values.length > MAX_POINTS) return null;
      if (!values.every(isPair)) return null;
    } else {
      if (values.length !== labels.length) return null;
      if (pie && !values.every((v) => isNumber(v) && v >= 0)) return null;
      if (pie && !values.some(Boolean)) return null;
      if (!values.every((v) => v === null || isNumber(v))) return null;
    }
  }

  return {
    type,
    title: json.title,
    unit: optionalText(json.unit),
    stacked: json.stacked === true && (type === "bar" || type === "area"),
    xLabel: optionalText(json.xLabel),
    yLabel: optionalText(json.yLabel),
    labels: labels.map(String),
    series: series.map(({ name, values }) => ({ name, values })),
  };
}

const plain = new Intl.NumberFormat(undefined, { maximumFractionDigits: 10 });
const compact = new Intl.NumberFormat(undefined, { notation: "compact" });

export function Chart({ chart }: { chart: ChartData }) {
  const root = useRef<HTMLElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let drawn: { destroy(): void } | undefined;
    let gone = false;
    const draw = async () => {
      try {
        const { Chart } = await import("chart.js");
        if (gone) return;
        drawn?.destroy();
        Chart.defaults.font.family = getComputedStyle(root.current!).fontFamily;
        drawn = new Chart(canvas.current!, chartConfig(chart, root.current!));
      } catch (err) {
        console.error("chart:", err);
        if (!gone) setFailed(true);
      }
    };
    void draw();
    // A canvas doesn't follow CSS: redraw when Spark Chat's theme changes.
    const themed = new MutationObserver(() => void draw());
    themed.observe(document.documentElement, {
      attributeFilter: ["data-scheme", "style"],
    });
    return () => {
      gone = true;
      themed.disconnect();
      drawn?.destroy();
    };
    // A streaming reply parses the same block again for every new piece of text.
  }, [JSON.stringify(chart)]);

  return (
    <figure className="chart chart-card" ref={root}>
      <figcaption>{chart.title}</figcaption>
      {!failed && (
        <div className="chart-canvas">
          <canvas ref={canvas} role="img" aria-label={chart.title}></canvas>
        </div>
      )}
      <details open={failed}>
        <summary>View data</summary>
        <div className="chart-data md">
          <DataTable chart={chart} />
        </div>
      </details>
    </figure>
  );
}

function DataTable({ chart }: { chart: ChartData }) {
  const { type, labels, series, unit } = chart;
  const scatter = type === "scatter";
  const cell = (value: Value | undefined) =>
    typeof value === "number" ? plain.format(value) : "–";
  const withUnit = (name: string) => (unit ? `${name} (${unit})` : name);
  const head = scatter
    ? ["", chart.xLabel || "x", withUnit(chart.yLabel || "y")]
    : ["", ...series.map(({ name }) => withUnit(name))];
  const rows = scatter
    ? series.flatMap(({ name, values }) =>
        (values as [number, number][]).map(([x, y]) => [
          name,
          cell(x),
          cell(y),
        ]),
      )
    : labels.map((label, i) => [
        label,
        ...series.map(({ values }) => cell(values[i])),
      ]);
  return (
    <table>
      <thead>
        <tr>
          {head.map((text) => (
            <th>{text}</th>
          ))}
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr>
            {row.map((text) => (
              <td>{text}</td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function chartConfig(chart: ChartData, root: HTMLElement): ChartConfiguration {
  const { type, labels, series, stacked, unit } = chart;
  const css = getComputedStyle(root);
  const token = (name: string) => css.getPropertyValue(name).trim();
  const colors = Array.from({ length: MAX_SERIES }, (_, i) =>
    token(`--chart-${i + 1}`),
  );
  const surface = token("--chart-surface");
  const muted = token("--muted");
  const scatter = type === "scatter";
  const pie = type === "pie";
  const lines = type === "line" || type === "area";

  const withUnit = (value: number) =>
    plain.format(value) + (unit && (unit === "%" ? unit : ` ${unit}`));
  const tick = (value: number | string) =>
    Math.abs(Number(value)) >= 10_000
      ? compact.format(Number(value))
      : plain.format(Number(value));
  const shorten = (text: string) =>
    text.length > 24 ? text.slice(0, 23) + "…" : text;
  const axisTitle = (text: string) => ({
    display: !!text,
    text,
    color: muted,
  });

  const bars = labels.length * (stacked ? 1 : series.length);
  const barThickness = ({ chart }: { chart: { width: number } }) =>
    Math.max(
      1,
      Math.min(stacked ? 36 : 24, (0.75 * (chart.width - 60)) / bars),
    );

  const datasets = series.map(({ name, values }, i) => {
    const color = colors[i]!;
    const base = { label: shorten(name), data: values, backgroundColor: color };
    if (pie)
      return {
        ...base,
        backgroundColor: colors,
        borderColor: surface,
        borderWidth: 2,
      };
    if (scatter)
      return {
        ...base,
        borderColor: surface,
        borderWidth: 1,
        pointRadius: 5,
        pointHoverRadius: 6,
      };
    if (lines)
      return {
        ...base,
        // 8-digit hex: the colors in chart.scss have no alpha.
        backgroundColor:
          type === "area" ? color + (stacked ? "80" : "1a") : color,
        borderColor: color,
        borderWidth: 2,
        pointBackgroundColor: color,
        pointBorderWidth: 0,
        pointRadius: labels.length > 30 ? 0 : 3,
        pointHoverRadius: 5,
        fill: type === "area" && (stacked && i > 0 ? "-1" : "origin"),
      };
    return {
      ...base,
      // A fixed thickness keeps the bars of a group together.
      barThickness,
      borderRadius: stacked ? 0 : 4,
      borderColor: surface,
      borderWidth: stacked ? { top: 1 } : bars > 60 ? 0 : { left: 1, right: 1 },
      borderSkipped: stacked ? false : "start",
    };
  }) as ChartDataset[];

  return {
    type: type === "area" ? "line" : type,
    data: { labels: labels.map(shorten), datasets },
    options: {
      animation: false,
      maintainAspectRatio: false,
      color: css.color,
      interaction:
        pie || scatter
          ? { mode: "nearest", intersect: true }
          : { mode: "index", intersect: false },
      scales: pie
        ? {}
        : {
            x: {
              type: scatter ? "linear" : "category",
              stacked,
              title: axisTitle(scatter ? chart.xLabel : ""),
              grid: { display: scatter, color: token("--border") },
              border: { color: token("--border") },
              ticks: { color: muted, ...(scatter && { callback: tick }) },
            },
            y: {
              stacked,
              beginAtZero: type === "bar" || type === "area",
              title: axisTitle(
                scatter && chart.yLabel
                  ? chart.yLabel + (unit && ` (${unit})`)
                  : unit,
              ),
              grid: { color: token("--border") },
              border: { display: false },
              ticks: { color: muted, callback: tick },
            },
          },
      plugins: {
        legend: {
          display: pie || series.length > 1,
          position: "bottom",
          labels: { boxWidth: 10, boxHeight: 10, color: css.color },
        },
        tooltip: {
          callbacks: {
            label: ({ dataset, label, raw, dataIndex }) => {
              if (Array.isArray(raw))
                return `${dataset.label}: ${plain.format(raw[0])}, ${withUnit(raw[1])}`;
              if (!pie) return `${dataset.label}: ${withUnit(raw as number)}`;
              if (unit === "%") return `${label}: ${withUnit(raw as number)}`;
              const values = series[0]!.values as number[];
              const total = values.reduce((sum, value) => sum + value, 0);
              const share =
                Math.round((values[dataIndex]! / total) * 1000) / 10;
              return `${label}: ${withUnit(raw as number)} (${share}%)`;
            },
          },
        },
      },
    },
  };
}
