import { api, type Burst, type Latency, type WalletInfo } from "../api";
import { field, h, page, toggle } from "../dom";
import { log } from "../log";

const METHODS = ["get_info", "get_balance", "get_budget", "list_transactions"];
const SVG = "http://www.w3.org/2000/svg";

const tiles = (values: [string, string, string?][]) =>
  h(
    "div",
    { className: "tiles" },
    ...values.map(([name, value, tone]) =>
      h(
        "div",
        { className: "tile inset" },
        h("span", { className: "hint" }, name),
        h("strong", { className: tone ?? "" }, value),
      ),
    ),
  );

// One bar per request, in order; a lost reply is a short red bar.
function chart(samples: (number | null)[]) {
  const top = Math.max(1, ...samples.map((ms) => ms ?? 0));
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", `0 0 ${samples.length * 10} 100`);
  svg.setAttribute("preserveAspectRatio", "none");
  svg.setAttribute("class", "chart");
  samples.forEach((ms, index) => {
    const height = ms === null ? 8 : Math.max(3, (ms / top) * 100);
    const bar = document.createElementNS(SVG, "rect");
    bar.setAttribute("x", String(index * 10 + 1));
    bar.setAttribute("y", String(100 - height));
    bar.setAttribute("width", "8");
    bar.setAttribute("height", String(height));
    if (ms === null) bar.setAttribute("class", "lost");
    const title = document.createElementNS(SVG, "title");
    title.textContent = ms === null ? `#${index + 1}: no reply` : `#${index + 1}: ${ms} ms`;
    bar.append(title);
    svg.append(bar);
  });
  return svg;
}

function burstResult(method: string, burst: Burst) {
  const { tally } = burst;
  const [tone, verdict] = tally.rejected
    ? ["warn", `The relays turned away ${tally.rejected} requests, so the wallet never saw the whole burst.`]
    : burst.stalled
      ? ["fail", `The wallet stopped answering: ${burst.stalled}`]
      : tally.limited
        ? ["pass", "The wallet rate limited the burst and kept answering afterwards."]
        : tally.silent
          ? ["fail", "Requests were dropped without a RATE_LIMITED reply."]
          : ["warn", "Every request was answered. No rate limit was seen at this size."];
  return [
    h("p", { className: tone }, verdict),
    tiles([
      ["Sent", String(tally.sent)],
      ["Answered", String(tally.answered)],
      ["Rate limited", String(tally.limited), "pass"],
      ["No reply", String(tally.silent), tally.silent ? "fail" : ""],
    ]),
    h("p", { className: "hint" }, `${method}, ${(burst.ms / 1000).toFixed(1)} s for the burst.`),
  ];
}

function latencyResult(method: string, latency: Latency) {
  const ms = (value: number | null) => (value === null ? "–" : `${value} ms`);
  const lost = latency.samples.filter((sample) => sample === null).length;
  return [
    tiles([
      ["Fastest", ms(latency.min)],
      ["Median", ms(latency.median)],
      ["95th percentile", ms(latency.p95)],
      ["Slowest", ms(latency.max)],
    ]),
    chart(latency.samples),
    h(
      "p",
      { className: lost ? "fail" : "hint" },
      `${latency.samples.length} ${method} requests, one at a time. ${lost} without a reply.`,
    ),
  ];
}

export function advancedView(info: WalletInfo, setBusy: (busy: boolean) => void) {
  const select = () =>
    h(
      "select",
      {},
      ...METHODS.filter((m) => m === "get_info" || info.methods.includes(m)).map((m) =>
        h("option", { value: m }, m),
      ),
    );
  const buttons: HTMLButtonElement[] = [];
  const allowed = toggle("I may load test this wallet and its relay", "public relays can block you for this");

  const tool = (
    title: string,
    about: string,
    label: string,
    size: { value: number; max: number },
    needsConsent: boolean,
    run: (method: string, count: number) => Promise<Node[]>,
  ) => {
    const method = select();
    const count = h("input", { type: "number", min: "1", max: String(size.max), value: String(size.value) });
    const button = h("button", { type: "submit", className: "primary" }, label);
    const result = h("div", { role: "status" });
    buttons.push(button);
    if (needsConsent) {
      button.disabled = true;
      allowed.input.addEventListener("change", () => (button.disabled = !allowed.input.checked));
    }

    const submit = async (event: Event) => {
      event.preventDefault();
      const before = buttons.map((b) => b.disabled);
      buttons.forEach((b) => (b.disabled = true));
      setBusy(true);
      result.replaceChildren(h("p", { className: "hint" }, "Running…"));
      try {
        result.replaceChildren(...(await run(method.value, Number(count.value) || 0)));
      } catch (reason) {
        result.replaceChildren(h("p", { className: "error" }, String(reason)));
        log("error", `${title}: ${reason}`);
      } finally {
        buttons.forEach((b, i) => (b.disabled = before[i]));
        setBusy(false);
      }
    };

    return h(
      "form",
      { className: "card", onsubmit: submit },
      h("h3", {}, title),
      h("p", { className: "hint" }, about),
      h(
        "div",
        { className: "grid two" },
        field("Method", method),
        field(`Requests (up to ${size.max})`, count),
      ),
      needsConsent && allowed.row,
      button,
      result,
    );
  };

  return page(
    "Advanced",
    "Load tests. They only send read-only methods, so nothing is paid or created.",
    tool(
      "Rate limit",
      "Sends the requests back to back, then checks the wallet still answers 5 seconds later. Large bursts take a while.",
      "Send burst",
      { value: 60, max: 1000 },
      true,
      async (method, count) => {
        const burst = await api.burst({ method, count });
        log(burst.stalled ? "error" : "info", `Burst of ${count} ${method}`, burst);
        return burstResult(method, burst);
      },
    ),
    tool(
      "Response time",
      "Sends requests one after another and times each round trip.",
      "Measure",
      { value: 10, max: 50 },
      false,
      async (method, count) => {
        const latency = await api.latency({ method, count });
        log("info", `Response time of ${count} ${method}`, latency);
        return latencyResult(method, latency);
      },
    ),
  );
}
