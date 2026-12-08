import type { WalletInfo } from "../api";
import { h, json, page } from "../dom";

export function overviewView(info: WalletInfo, open: (tab: string) => void) {
  const tile = (name: string, value: string) =>
    h("div", { className: "card tile" }, h("span", { className: "hint" }, name), h("strong", {}, value));
  const copy = h("button", { type: "button", className: "link" }, "Copy");
  copy.addEventListener("click", () => navigator.clipboard.writeText(info.wallet));

  return page(
    "Overview",
    "What the wallet service says about itself.",
    info.problem && h("p", { className: "notice" }, `${info.problem}. Check that the wallet is online.`),
    h(
      "div",
      { className: "tiles" },
      tile("Network", info.network ?? "Not reported"),
      tile("Methods", String(info.methods.length)),
      tile("Encryption", info.encryption.join(", ") || "nip04"),
      tile("Relays", String(info.relays.length)),
    ),
    h(
      "div",
      { className: "card" },
      h("h3", {}, "Wallet pubkey", copy),
      h("p", { className: "mono selectable" }, info.wallet),
      h("h3", {}, "Relays"),
      ...info.relays.map((relay) => h("p", { className: "mono selectable" }, relay)),
    ),
    h(
      "div",
      { className: "card" },
      h("h3", {}, "Advertised methods"),
      info.methods.length
        ? h("div", { className: "chips" }, ...info.methods.map((m) => h("span", { className: "chip" }, m)))
        : h("p", { className: "hint" }, "No info event was found."),
    ),
    h(
      "div",
      { className: "actions" },
      h("button", { type: "button", className: "primary", onclick: () => open("Checks") }, "Run checks"),
      h("button", { type: "button", onclick: () => open("Requests") }, "Try a request"),
    ),
    info.get_info && h("details", { className: "card" }, h("summary", {}, "get_info reply"), json(info.get_info)),
  );
}
