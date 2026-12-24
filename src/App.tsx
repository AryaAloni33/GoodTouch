import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { enable, disable, isEnabled } from "@tauri-apps/plugin-autostart";
import "@fontsource-variable/outfit";
import "./App.css";

type Finger = { id: number; x: number; y: number };
type Side = "left" | "right" | "top";
type Edge = { action: string; reverse: boolean };
const sides: Side[] = ["left", "right", "top"];
const actions = {
  none: "None",
  volume: "Volume",
  brightness: "Brightness",
  scroll: "Scroll",
  tracks: "Previous / next track",
  seek: "Seek video",
};
const defaults = {
  enabled: true,
  zone: 8,
  step: 4,
  left: { action: "brightness", reverse: false },
  right: { action: "volume", reverse: false },
  top: { action: "tracks", reverse: false },
};
type Theme = "light" | "dark" | "amoled";

function load() {
  try {
    return { ...defaults, ...JSON.parse(localStorage.getItem("settings-v2") ?? "{}") };
  } catch {
    return defaults;
  }
}

export default function App() {
  const [fingers, setFingers] = useState<Finger[]>([]);
  const [s, setS] = useState(load);
  const [theme, setTheme] = useState<Theme>(() =>
    (localStorage.getItem("theme") as Theme) ??
    (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light"),
  );
  const set = (change: Partial<typeof defaults>) => setS({ ...s, ...change });

  // Seeking sends arrow keys; stop them from changing a focused control here.
  useEffect(() => {
    const block = (e: KeyboardEvent) => {
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") e.preventDefault();
    };
    window.addEventListener("keydown", block);
    return () => window.removeEventListener("keydown", block);
  }, []);

  const [autostart, setAutostart] = useState(false);
  useEffect(() => {
    isEnabled().then(setAutostart).catch(console.error);
  }, []);
  const toggleAutostart = async (on: boolean) => {
    await (on ? enable() : disable());
    setAutostart(await isEnabled());
  };

  useEffect(() => {
    const off = listen<Finger[]>("fingers", (e) => setFingers(e.payload));
    return () => void off.then((f) => f());
  }, []);

  useEffect(() => {
    localStorage.setItem("settings-v2", JSON.stringify(s));
    invoke("set_settings", { config: s });
  }, [s]);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("theme", theme);
  }, [theme]);

  const touched = (side: Side) =>
    fingers.some((f) =>
      side === "left" ? f.x <= s.zone : side === "right" ? f.x >= 100 - s.zone : f.y <= s.zone,
    );
  const setEdge = (side: Side, change: Partial<Edge>) => set({ [side]: { ...s[side], ...change } });

  const slider = (key: "zone" | "step", title: string, hint: string, min: number, max: number) => (
    <label className="setting">
      <span className="row">{title}<output>{s[key]}%</output></span>
      <input type="range" min={min} max={max} value={s[key]} onChange={(e) => set({ [key]: +e.target.value })} />
      <span className="hint">{hint}</span>
    </label>
  );

  return (
    <div className="app" onContextMenu={(e) => e.preventDefault()}>
      <header>
        <h1>GoodTouch</h1>
        <div className="segment" role="group" aria-label="Theme">
          {(["light", "dark", "amoled"] as const).map((t) => (
            <button key={t} aria-pressed={theme === t} onClick={() => setTheme(t)}>
              {{ light: "Light", dark: "Dark", amoled: "AMOLED" }[t]}
            </button>
          ))}
        </div>
      </header>

      <main>
        <section className="card preview">
          <div className="row">
            <h2>Touchpad</h2>
            <span className="hint">{!s.enabled ? "Paused" : fingers.length ? `${fingers.length} touching` : "Ready"}</span>
          </div>
          <div className="map">
            {sides.map((side) => (
              <div key={side} className={`tag tag-${side}`}>
                <span className="hint">{side[0].toUpperCase() + side.slice(1)} edge</span>
                <span>{actions[s[side].action as keyof typeof actions]}</span>
              </div>
            ))}
          <div className="fit">
            <div className={s.enabled ? "pad" : "pad off"}>
              {sides.map((side) => s[side].action !== "none" && (
                <div key={side} className={`strip strip-${side} ${touched(side) ? "lit" : ""}`}
                  style={side === "top" ? { height: `${s.zone}%`, left: `${s.zone}%`, right: `${s.zone}%` } : { width: `${s.zone}%` }} />
              ))}
              {fingers.map((f) => (
                <span key={f.id} className="dot" style={{ left: `${f.x}%`, top: `${f.y}%` }} />
              ))}
            </div>
          </div>
          </div>
        </section>

        <div className="side">
          <label className="card row">
            <span>
              <h2>Edge gestures</h2>
              <span className="hint">{s.enabled ? "On" : "Off"}</span>
            </span>
            <input type="checkbox" role="switch" checked={s.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
          </label>
          <section className="card">
            {sides.map((side) => (
              <div className="setting" key={side}>
                <label className="row">
                  {side[0].toUpperCase() + side.slice(1)} edge
                  <select value={s[side].action} onChange={(e) => setEdge(side, { action: e.target.value })}>
                    {Object.entries(actions).map(([value, name]) => (
                      <option key={value} value={value}>{name}</option>
                    ))}
                  </select>
                </label>
                <label className="row hint">
                  Reverse direction
                  <input type="checkbox" role="switch" checked={s[side].reverse} onChange={(e) => setEdge(side, { reverse: e.target.checked })} />
                </label>
              </div>
            ))}
          </section>
          <label className="card row">
            Start with Windows
            <input type="checkbox" role="switch" checked={autostart} onChange={(e) => toggleAutostart(e.target.checked)} />
          </label>
          <section className="card">
            {slider("zone", "Edge width", "How much of each side responds", 4, 20)}
            {slider("step", "Travel per step", "Lower values change the level faster", 2, 10)}
          </section>
          <button className="reset" onClick={() => setS(defaults)}>Restore defaults</button>
        </div>
      </main>
    </div>
  );
}