import { h, json, page } from "../dom";
import { allEntries, clearLog, onLog, type Entry } from "../log";

export function logsView() {
  const list = h("ul", { className: "log" });
  const line = (entry: Entry) => {
    const summary = [
      h("span", { className: "mono hint" }, entry.time.toLocaleTimeString()),
      h("span", { className: `dot ${entry.level}` }),
      h("span", {}, entry.message),
    ];
    return entry.detail === undefined
      ? h("li", {}, h("div", { className: "line" }, ...summary))
      : h("li", {}, h("details", {}, h("summary", { className: "line" }, ...summary), json(entry.detail)));
  };
  list.append(...allEntries().map(line));
  onLog((entry) => list.prepend(line(entry)));

  const copy = h("button", { type: "button" }, "Copy as JSON");
  copy.addEventListener("click", () =>
    navigator.clipboard.writeText(JSON.stringify(allEntries(), null, 2)),
  );
  const clear = h("button", { type: "button" }, "Clear");
  clear.addEventListener("click", () => {
    clearLog();
    list.replaceChildren();
  });

  return page(
    "Logs",
    "Newest first, kept in memory only. Replies may include invoices and preimages.",
    h("div", { className: "actions" }, copy, clear),
    h("div", { className: "card" }, list),
  );
}
