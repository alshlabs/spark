import { Fragment, h } from "preact";
import {
  sum,
  UsageChart,
  type UsageBucket,
  type UsageSeries,
} from "../components/usage-chart.tsx";
import { rx, useInject, useViewModel } from "../libs/rx.ts";
import {
  BackendService,
  type ModelUsage,
  type Usage,
} from "../services/backend.service.ts";

const METRICS = [
  { id: "tokens", name: "Tokens", format: formatTokens },
  { id: "cost", name: "Dollars", format: formatCost },
] as const;

/** `start` turns today's midnight into the start of the first bucket. Weeks start on Monday. */
const PERIODS = [
  { name: "Today", unit: "hour", start: () => {} },
  { name: "This Week", unit: "day", start: toMonday },
  { name: "This Month", unit: "day", start: (day: Date) => day.setDate(1) },
  { name: "7 days", unit: "day", start: (day: Date) => addDays(day, -6) },
  { name: "30 days", unit: "day", start: (day: Date) => addDays(day, -29) },
  {
    name: "90 days",
    unit: "week",
    start: (day: Date) => {
      toMonday(day);
      addDays(day, -12 * 7);
    },
  },
] as const;

type Period = (typeof PERIODS)[number];

class UsageViewModel {
  @rx accessor metric: (typeof METRICS)[number] = METRICS[0];
  @rx accessor period: Period = PERIODS[2];
  /** Null until first loaded. While another period loads, still the last one's. */
  @rx accessor usage: Usage | null = null;
  @rx accessor loading = true;
  @rx accessor error = "";
  #abort?: AbortController;
  #backend: BackendService;

  constructor(backend: BackendService) {
    this.#backend = backend;
  }

  onInit() {
    this.load(this.period);
  }

  onDestroy() {
    this.#abort?.abort();
  }

  async load(period: Period) {
    this.#abort?.abort();
    const { signal } = (this.#abort = new AbortController());
    this.period = period;
    this.loading = true;
    this.error = "";
    try {
      const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
      const since = new Date();
      since.setHours(0, 0, 0, 0);
      period.start(since);
      const usage = await this.#backend.usage(
        since,
        period.unit,
        timeZone,
        signal,
      );
      if (signal.aborted) return;
      this.usage = usage;
    } catch (err) {
      if (signal.aborted) return;
      this.usage = null;
      this.error = err instanceof Error ? err.message : String(err);
    }
    this.loading = false;
  }

  /** Those with usage. Colors go by position among all, so hiding one doesn't change the others. */
  get models(): Array<ModelUsage & UsageSeries> {
    return (this.usage?.models ?? [])
      .map((model, i) => ({
        ...model,
        color: model.name === "Other" ? "other" : String(i),
      }))
      .filter(({ tokens, cost }) => sum(tokens) > 0 || sum(cost) > 0);
  }

  get buckets(): UsageBucket[] {
    const { models, metric, usage } = this;
    if (!usage) return [];
    return usage.buckets.map((start, i) => {
      const from = new Date(start);
      return {
        label: usage.unit === "hour" ? formatHour(from) : formatDate(from),
        title: bucketTitle(from, usage.unit),
        values: models.map((model) => model[metric.id][i]!),
      };
    });
  }
}

export function UsagePanel() {
  const vm = useViewModel(UsageViewModel, [useInject(BackendService)]);
  const { metric, usage, models } = vm;
  const total = sum(models.flatMap((model) => model[metric.id]));

  return (
    <>
      <section>
        <h3>Usage</h3>
        <p>Everything on your key, including other apps such as Copilot.</p>
        <div className="usage-filters">
          <div className="usage-options" role="group" aria-label="Period">
            {PERIODS.map((period) => (
              <button
                key={period.name}
                aria-pressed={period === vm.period}
                onClick={() => vm.load(period)}
              >
                {period.name}
              </button>
            ))}
          </div>
          <div className="usage-options" role="group" aria-label="Show">
            {METRICS.map((option) => (
              <button
                key={option.id}
                aria-pressed={option === metric}
                onClick={() => (vm.metric = option)}
              >
                {option.name}
              </button>
            ))}
          </div>
        </div>
        {vm.error && <p role="alert">Unable to load your usage: {vm.error}</p>}
        {!usage && vm.loading && <p role="status">Loading…</p>}
        {usage && models.length === 0 && (
          <p className={vm.loading ? "usage-loading" : ""}>
            No usage in this period.
          </p>
        )}
        {usage && models.length > 0 && (
          <div
            className={vm.loading ? "usage-loading" : ""}
            aria-busy={vm.loading}
          >
            <dl className="usage-totals">
              <div>
                <dt>Total tokens</dt>
                <dd>{formatTokens(sum(models.flatMap((m) => m.tokens)))}</dd>
              </div>
              <div>
                <dt>Total cost</dt>
                <dd>{formatCost(sum(models.flatMap((m) => m.cost)))}</dd>
              </div>
              <div title="Share of input tokens read from the provider's prompt cache">
                <dt>Cache hit ratio</dt>
                <dd>{formatCacheRatio(models)}</dd>
              </div>
            </dl>
            <UsageChart
              label={`${metric.name} per ${usage.unit} by model`}
              series={models}
              buckets={vm.buckets}
              format={metric.format}
            />
          </div>
        )}
      </section>
      {models.length > 0 && (
        <section className={vm.loading ? "usage-loading" : ""}>
          <h3>By model</h3>
          {models
            .map((model) => ({ ...model, value: sum(model[metric.id]) }))
            .sort(
              (a, b) =>
                Number(a.color === "other") - Number(b.color === "other") ||
                b.value - a.value,
            )
            .map((model) => (
              <div key={model.color} className="settings-row usage-model">
                <i className={`usage-color-${model.color}`} />
                {model.name}
                <div className="usage-model-value">
                  <small>{formatCacheRatio([model])} cached</small>
                  {METRICS.map(({ id, format }) => (
                    <span key={id} data-selected={id === metric.id}>
                      {format(sum(model[id]))}
                    </span>
                  ))}
                </div>
                <small>
                  {total > 0 ? Math.round((model.value / total) * 100) : 0}%
                </small>
              </div>
            ))}
        </section>
      )}
    </>
  );
}

function formatCacheRatio(models: ModelUsage[]) {
  const input = sum(models.map(({ inputTokens }) => inputTokens));
  const cached = sum(models.map(({ cachedTokens }) => cachedTokens));
  return input > 0 ? `${Math.round((cached / input) * 100)}%` : "–";
}

function formatTokens(value: number) {
  return value.toLocaleString("en", {
    notation: "compact",
    maximumFractionDigits: 1,
  });
}

function formatCost(value: number) {
  return value.toLocaleString("en", {
    style: "currency",
    currency: "USD",
    minimumFractionDigits: 2,
  });
}

function bucketTitle(from: Date, unit: Usage["unit"]) {
  if (unit === "hour") {
    const to = new Date(from.getTime() + 3_600_000);
    return `${formatHour(from)} – ${formatHour(to)}`;
  }
  if (unit === "day") return formatDate(from, "short");
  const to = new Date(from);
  addDays(to, 6);
  const now = new Date();
  return `${formatDate(from)} – ${formatDate(to < now ? to : now)}`;
}

function addDays(date: Date, days: number) {
  date.setDate(date.getDate() + days);
}

function toMonday(date: Date) {
  addDays(date, -((date.getDay() + 6) % 7));
}

function formatHour(date: Date) {
  return date.toLocaleTimeString("en-AU", { hour: "numeric" });
}

function formatDate(date: Date, weekday?: "short") {
  return date.toLocaleDateString("en-AU", {
    weekday,
    day: "numeric",
    month: "short",
  });
}
