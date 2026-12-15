import { api, type WalletInfo } from "../api";
import { h, icon, logo, secretInput } from "../dom";
import { log } from "../log";

const STEPS: [string, string][] = [
  ["relays", "Connecting to relays"],
  ["info", "Reading wallet info"],
  ["get_info", "Waiting for the wallet to answer"],
];

const SAFETY: [Parameters<typeof icon>[0], string, string][] = [
  ["lock", "Stays on this computer", "Held in memory only. Never saved, logged or shown again."],
  ["shield", "Mainnet needs your OK", "Test networks pay right away. Real bitcoin needs a tick each time."],
  ["trash", "Use a test connection", "Give it a small budget and delete it when you're done."],
];

export function connectView(onConnected: (info: WalletInfo) => Promise<void>) {
  const uri = secretInput("nostr+walletconnect://…");
  uri.ariaLabel = "Connection string";
  const error = h("p", { className: "error", role: "alert" });
  const button = h("button", { type: "submit", className: "primary" }, "Connect");
  const cancel = h("button", { type: "button", hidden: true }, "Cancel");
  const steps = STEPS.map(([, label]) => h("li", {}, h("span", { className: "dot" }), label));
  const progress = h("ul", { className: "steps", hidden: true }, ...steps);
  let attempt = 0;

  void api.onConnectStep((step) => {
    const current = STEPS.findIndex(([name]) => name === step);
    steps.forEach((item, index) => {
      item.className = index < current ? "done" : index === current ? "active" : "";
    });
  });

  const idle = () => {
    button.disabled = false;
    button.textContent = "Connect";
    cancel.hidden = true;
    progress.hidden = true;
  };

  cancel.addEventListener("click", () => {
    attempt += 1;
    void api.disconnect();
    idle();
  });

  const submit = async (event: Event) => {
    event.preventDefault();
    if (!uri.value.trim()) {
      error.textContent = "Paste a connection string first.";
      return;
    }
    const mine = ++attempt;
    error.textContent = "";
    button.disabled = true;
    button.textContent = "Connecting…";
    cancel.hidden = false;
    progress.hidden = false;
    steps.forEach((item) => (item.className = ""));
    const request = api.connect(uri.value);
    // Rust has it now; the page doesn't keep a copy.
    uri.value = "";
    try {
      const info = await request;
      if (mine !== attempt) return;
      log("ok", "Connected", { wallet: info.wallet, relays: info.relays });
      await onConnected(info);
    } catch (reason) {
      if (mine !== attempt) return;
      error.textContent = String(reason);
      idle();
    }
  };

  return h(
    "main",
    { className: "connect" },
    h(
      "form",
      { className: "card", onsubmit: submit },
      h("div", { className: "mark" }, logo()),
      h("h1", {}, "NWC Check"),
      h("p", { className: "hint" }, "Paste a wallet connection to start testing."),
      uri,
      error,
      button,
      progress,
      cancel,
      h(
        "ul",
        { className: "safety" },
        ...SAFETY.map(([name, title, text]) =>
          h("li", {}, icon(name), h("div", {}, h("strong", {}, title), h("span", { className: "hint" }, text))),
        ),
      ),
    ),
  );
}
