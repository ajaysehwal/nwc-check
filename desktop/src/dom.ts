// Builds elements with text nodes only, so nothing a wallet sends is ever parsed as HTML.
type Child = Node | string | null | false | undefined;
type Props = Record<string, unknown>;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Props = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith("on")) {
      element.addEventListener(name.slice(2), value as EventListener);
    } else if (name in element && name !== "list") {
      (element as unknown as Props)[name] = value;
    } else {
      element.setAttribute(name, String(value));
    }
  }
  element.append(...children.filter((child): child is Node | string => !!child));
  return element;
}

export const json = (value: unknown) =>
  h("pre", { className: "code" }, JSON.stringify(value, null, 2));

export const field = (label: string, control: HTMLElement, hint?: string) =>
  h(
    "label",
    { className: "field" },
    h("span", { className: "label" }, label),
    control,
    hint && h("span", { className: "hint" }, hint),
  );

export const toggle = (label: string, hint?: string) => {
  const input = h("input", { type: "checkbox" });
  const row = h(
    "label",
    { className: "toggle" },
    input,
    h("span", {}, label, hint && h("span", { className: "hint" }, hint)),
  );
  return { input, row };
};

/** The consent needed before a payment can use real bitcoin. */
export const realFunds = (network: string | null) => {
  const consent = toggle(
    network === "mainnet" ? "Spend real bitcoin on mainnet" : "This may spend real bitcoin",
    network === "mainnet"
      ? "Payments can't be undone. Keep the limit small."
      : "The wallet didn't report its network. Payments can't be undone.",
  );
  const box = h("div", { className: "real-funds", hidden: network !== null && network !== "mainnet" }, consent.row);
  return { input: consent.input, box };
};

export const secretInput = (placeholder: string) =>
  h("input", {
    type: "password",
    placeholder,
    autocomplete: "off",
    spellcheck: false,
    autocapitalize: "off",
  });

// Icons are drawn from path data, so no markup is ever parsed.
const ICONS = {
  power: "M12 3v9M6.4 6.4a8 8 0 1 0 11.2 0",
  overview: "M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z",
  requests: "M22 2 11 13M22 2l-7 20-4-9-9-4z",
  checks: "M9 11l3 3L22 4M21 12v7a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h11",
  advanced: "M9 3h6M10 3v6l-5 9a2 2 0 0 0 2 3h10a2 2 0 0 0 2-3l-5-9V3M7 15h10",
  logs: "M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01",
  lock: "M6 11h12a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-6a2 2 0 0 1 2-2zM8 11V7a4 4 0 0 1 8 0v4",
  shield: "M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z",
  trash: "M3 6h18M8 6V4h8v2M19 6l-1 14H6L5 6",
};

export function icon(name: keyof typeof ICONS) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICONS[name]);
  svg.append(path);
  return svg;
}

export const logo = () => h("img", { src: "/icon.svg", alt: "", className: "logo" });

export const page = (
  title: string,
  subtitle: string,
  ...children: (Node | string | null | false)[]
) =>
  h(
    "section",
    {},
    h("header", { className: "page" }, h("h2", {}, title), h("p", { className: "hint" }, subtitle)),
    ...children,
  );
