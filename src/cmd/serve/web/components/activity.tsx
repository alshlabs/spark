import { h } from "preact";
import { Icon } from "./icon.tsx";

/** Something the model did while replying. */
export function Activity({
  summary,
  request,
  response,
}: {
  summary: string;
  request?: string;
  response?: string;
}) {
  return (
    <details className="activity">
      <summary>
        {summary}
        <Icon name="chevron" size={12} />
      </summary>
      <div className="activity-body">
        {request && <Output label="Request" text={request} />}
        {response && <Output label="Response" text={response} />}
      </div>
    </details>
  );
}

function Output({ label, text }: { label: string; text: string }) {
  return (
    <div className="activity-output">
      {label}
      <pre>{text}</pre>
    </div>
  );
}
