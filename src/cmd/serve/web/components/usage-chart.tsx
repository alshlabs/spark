import { h } from "preact";
import { useState } from "preact/hooks";

/** Segments under about a pixel are left out: the gaps around them would lift the bar. */
const MIN_SHARE = 0.005;

export interface UsageBucket {
  /** Short, for the axis: "3 Dec". */
  label: string;
  /** In full, for the details: "Thu 3 Dec". */
  title: string;
  /** One per series. */
  values: number[];
}

export interface UsageSeries {
  name: string;
  /** Suffix of its `usage-color-` class. */
  color: string;
}

/** Stacked columns, one per bucket. Hover, tap or use the arrow keys for a bucket's details. */
export function UsageChart({
  label,
  series,
  buckets,
  format,
}: {
  label: string;
  /** From the bottom of the stack up. */
  series: UsageSeries[];
  buckets: UsageBucket[];
  format: (value: number) => string;
}) {
  const [active, setActive] = useState(-1);
  const totals = buckets.map(({ values }) => sum(values));
  const step = tickStep(Math.max(...totals));
  const ticks = Math.max(1, Math.ceil(Math.max(...totals) / step));
  const top = ticks * step;
  const labelEvery = Math.ceil(buckets.length / 7);
  const shown = buckets[active];

  const onKeyDown = (e: KeyboardEvent) => {
    const last = buckets.length - 1;
    if (e.key === "ArrowRight") setActive(Math.min(active + 1, last));
    else if (e.key === "ArrowLeft") setActive(Math.max(active - 1, 0));
    else return;
    e.preventDefault();
  };

  return (
    <div
      className="usage-chart"
      role="group"
      aria-label={`${label}. Use the arrow keys to read each bar.`}
      tabIndex={0}
      onKeyDown={onKeyDown}
      onFocus={(e) => {
        if (e.currentTarget.matches(":focus-visible"))
          setActive(buckets.length - 1);
      }}
      onBlur={() => setActive(-1)}
      onPointerLeave={() => setActive(-1)}
    >
      {Array.from({ length: ticks + 1 }, (_, i) => (
        <div
          key={i}
          className="usage-chart-tick"
          style={{ bottom: `${(i / ticks) * 100}%` }}
        >
          <span>{format(i * step)}</span>
        </div>
      ))}
      <div className="usage-chart-columns">
        {buckets.map(({ label, values }, i) => (
          <div
            key={i}
            className={`usage-chart-column ${i === active ? "active" : ""}`}
            onPointerEnter={() => setActive(i)}
            onPointerDown={() => setActive(i)}
          >
            <div
              className="usage-chart-bar"
              style={{ height: `${(totals[i]! / top) * 100}%` }}
            >
              {values.map(
                (value, s) =>
                  value / top > MIN_SHARE && (
                    <div
                      key={s}
                      className={`usage-color-${series[s]!.color}`}
                      style={{ flexGrow: value }}
                    />
                  ),
              )}
            </div>
            {i % labelEvery === 0 && <small>{label}</small>}
          </div>
        ))}
      </div>
      {shown && (
        <div
          className="usage-chart-details"
          role="status"
          style={
            active < buckets.length / 2
              ? {
                  left: `min(${((active + 1) / buckets.length) * 100}%, 100% - 248px)`,
                }
              : {
                  right: `min(${(1 - active / buckets.length) * 100}%, 100% - 248px)`,
                }
          }
        >
          <div>
            {shown.title}
            <b>{format(totals[active]!)}</b>
          </div>
          {series
            .map(({ name, color }, s) => (
              <div key={name}>
                <i className={`usage-color-${color}`} />
                <span>{name}</span>
                <b>{format(shown.values[s]!)}</b>
              </div>
            ))
            .reverse()}
        </div>
      )}
    </div>
  );
}

export function sum(values: number[]) {
  return values.reduce((total, value) => total + value, 0);
}

/** A round step that splits `max` into at most five. */
function tickStep(max: number) {
  if (max <= 0) return 1;
  const power = 10 ** Math.floor(Math.log10(max / 5));
  return [1, 2, 5, 10].map((n) => n * power).find((s) => max / s <= 5)!;
}
