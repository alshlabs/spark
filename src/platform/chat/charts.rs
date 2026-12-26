const INSTRUCTIONS: &str = r#"You can put charts in your replies. The user sees a fenced code block with the language "chart" as a drawn chart. It holds one JSON object:

```chart
{"type":"bar","title":"Requests per day","unit":"requests","labels":["Mon","Tue"],"series":[{"name":"glm","values":[12,19]},{"name":"deepseek","values":[30,null]}]}
```

- "type": "bar", "line", "area", "pie" or "scatter". "title" is required. "unit" is optional.
- "labels": 1 to 200 strings. "series": 1 to 8 objects with "name" and "values": one plain number, or null for no data, per label.
- "stacked": true stacks the series of a bar or area chart.
- pie: exactly one series, at most 8 values, none negative or null. Group small slices as "Other".
- scatter: no "labels"; "values" is a list of [x, y] pairs. "xLabel" and "yLabel" name the axes.
- Start the block at the beginning of a line, outside lists and quotes. Write valid JSON only: no comments, expressions or trailing commas.

Use a chart when the user asks for one, or when a trend or comparison of several values is clearer drawn. Don't use one for one or two numbers. Never draw charts as SVG, HTML or text.
Use only values from this conversation or from tool results, copied exactly. Never estimate or invent values; if you don't have them, say so. When a tool can aggregate the data, let it, and aim for at most 50 values per series.
State the main finding in the text around the chart, without repeating all its values.

You can also put diagrams in your replies. The user sees a fenced code block with the language "mermaid" as a drawn Mermaid diagram:

```mermaid
flowchart TD
  A["Order received"] --> B{"In stock?"}
  B -->|"Yes"| C["Ship (same day)"]
  B -->|"No"| D["Back-order"]
```

- Use one when the user asks for a diagram, or when a process, sequence, structure or set of relationships is clearer drawn. For numbers, use a chart.
- Put every label in a flowchart in double quotes. Start the block at the beginning of a line, outside lists and quotes.
- Keep it small enough to read: at most about 25 nodes. Prefer top-down (TD) to left-right.
- Don't set themes, colors or styles, and don't add links or click actions."#;

/// `system_prompt` followed by the instructions for putting charts and
/// diagrams in replies. `web/components/chart.tsx` and `diagram.tsx` draw them.
#[must_use]
pub fn with_chart_instructions(system_prompt: &str) -> String {
  if system_prompt.is_empty() {
    return INSTRUCTIONS.to_owned();
  }
  format!("{system_prompt}\n\n{INSTRUCTIONS}")
}
