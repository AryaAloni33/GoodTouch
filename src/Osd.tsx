import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";

export default function Osd() {
  const [level, setLevel] = useState<number | null>(null);

  useEffect(() => {
    document.documentElement.style.background = "transparent";
    let timer = 0;
    const off = listen<number>("brightness", (e) => {
      setLevel(e.payload);
      clearTimeout(timer);
      timer = window.setTimeout(() => setLevel(null), 1500);
    });
    return () => void off.then((f) => f());
  }, []);

  if (level === null) return null;
  return (
    <div style={{ display: "flex", alignItems: "center", gap: 14, height: 52, margin: 6, padding: "0 18px", borderRadius: 12, background: "#2b2d31", color: "#fff", font: "14px 'Segoe UI', sans-serif" }}>
      <span aria-label="Brightness" style={{ fontSize: 20 }}>☀</span>
      <div style={{ flex: 1, height: 4, borderRadius: 2, background: "#ffffff33" }}>
        <div style={{ width: `${level}%`, height: "100%", borderRadius: 2, background: "#5b8cff" }} />
      </div>
      <span style={{ width: 28, textAlign: "right" }}>{level}</span>
    </div>
  );
}