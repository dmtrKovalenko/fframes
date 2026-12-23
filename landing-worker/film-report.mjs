// Local, read-only report. Keep the Stats API key outside the deployed site.
const goals = ["Default film shown", "Default film watched"];
const key = process.env.PLAUSIBLE_API_KEY;
if (!key) {
  console.error("Set PLAUSIBLE_API_KEY to a Plausible Stats API key.");
  process.exit(1);
}

const dates = process.argv.slice(2);
const range = dates.length > 1 ? dates : (dates[0] ?? "30d");
const response = await fetch("https://plausible.io/api/v2/query", {
  method: "POST",
  headers: {
    Authorization: `Bearer ${key}`,
    "Content-Type": "application/json",
  },
  body: JSON.stringify({
    site_id: "fframes.studio",
    date_range: range,
    metrics: ["visitors"],
    dimensions: ["event:props:variant", "event:goal"],
    filters: [["is", "event:goal", goals]],
  }),
});
if (!response.ok) {
  console.error(
    `Plausible returned HTTP ${response.status}. Check the key, goal names and date range.`
  );
  process.exit(1);
}

const { results } = await response.json();
const counts = new Map();
for (const {
  dimensions: [variant, goal],
  metrics: [visitors],
} of results) {
  if (!/^showcase-v\d+\/[a-z0-9-]+$/.test(variant)) continue;
  if (!counts.has(variant)) counts.set(variant, [0, 0]);
  counts.get(variant)[goals.indexOf(goal)] = visitors;
}
if (!counts.size) {
  console.log(
    "No showcase test data in this period. Check both goals and the variant property."
  );
} else {
  const rows = [];
  for (const variant of [...counts.keys()].sort()) {
    const [experiment, film] = variant.split("/");
    const [shown, watched] = counts.get(variant);
    const rate =
      shown && watched <= shown
        ? ((100 * watched) / shown).toFixed(1) + "%"
        : "Check date range";
    rows.push({ experiment, film, shown, watched, rate });
  }
  console.table(rows);
}
