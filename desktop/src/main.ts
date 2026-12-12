import { api, type WalletInfo } from "./api";
import { h, icon, logo } from "./dom";
import { advancedView } from "./views/advanced";
import { checksView } from "./views/checks";
import { connectView } from "./views/connect";
import { logsView } from "./views/logs";
import { overviewView } from "./views/overview";
import { requestsView } from "./views/requests";
import "./styles.css";

const app = document.querySelector<HTMLDivElement>("#app")!;

async function workspace(info: WalletInfo) {
  const disconnect = h(
    "button",
    { type: "button", className: "danger" },
    icon("power"),
    "Disconnect",
  );
  disconnect.addEventListener("click", async () => {
    await api.disconnect();
    // A reload drops every reply and log line held by the page.
    location.reload();
  });

  const setBusy = (busy: boolean) => (disconnect.disabled = busy);
  const views: Record<string, HTMLElement> = {
    Overview: overviewView(info, (tab) => open(tab)),
    Requests: requestsView(info),
    Checks: checksView(await api.catalog(), info.network, setBusy),
    Advanced: advancedView(info, setBusy),
    Logs: logsView(),
  };
  const tabs = Object.keys(views).map((name) =>
    h(
      "button",
      { type: "button", onclick: () => open(name) },
      icon(name.toLowerCase() as Parameters<typeof icon>[0]),
      name,
    ),
  );
  function open(name: string) {
    Object.entries(views).forEach(([key, view]) => (view.hidden = key !== name));
    tabs.forEach((tab) => tab.classList.toggle("active", tab.textContent === name));
  }
  open("Overview");

  const mainnet = info.network === "mainnet";
  app.replaceChildren(
    h(
      "div",
      { className: "workspace" },
      h(
        "nav",
        {},
        h("strong", { className: "brand" }, logo(), "NWC Check"),
        ...tabs,
        h("div", { className: "spacer" }),
        h(
          "span",
          { className: `network ${mainnet ? "mainnet" : ""}` },
          mainnet ? "MAINNET: real funds" : (info.network ?? "network unknown"),
        ),
        h("span", { className: "hint mono" }, `${info.wallet.slice(0, 12)}…`),
        disconnect,
      ),
      h("main", {}, ...Object.values(views)),
    ),
  );
}

window.addEventListener("unhandledrejection", (event) => console.error(event.reason));
app.replaceChildren(connectView(workspace));
