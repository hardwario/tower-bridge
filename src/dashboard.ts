import { mount } from "svelte";
import "uplot/dist/uPlot.min.css";
import "./app.css";
import { LANGUAGES, i18n } from "./lib/i18n/index.svelte";
import WebDashboard from "./views/WebDashboard.svelte";

const lang = navigator.languages
  .map((l) => LANGUAGES.find((x) => x.code === l.slice(0, 2).toLowerCase()))
  .find((x) => x !== undefined);
i18n.set(lang?.code ?? "en");
document.documentElement.lang = lang?.code ?? "en";

if (import.meta.env.DEV) await import("./dashboard-preview");

mount(WebDashboard, { target: document.body });
