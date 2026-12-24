import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import App from "./App";
import Osd from "./Osd";

ReactDOM.createRoot(document.getElementById("root")!).render(
  getCurrentWindow().label === "osd" ? <Osd /> : <App />,
);