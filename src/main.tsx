import ReactDOM from "react-dom/client";
import App from "./App";

declare global {
  interface Window {
    __TAURI__?: unknown;
    __TAURI_INTERNALS__?: unknown;
  }
}

function isTauriRuntime() {
  return (
    window.location.protocol === "tauri:" ||
    window.location.hostname === "tauri.localhost" ||
    Boolean(window.__TAURI__ || window.__TAURI_INTERNALS__)
  );
}

function BrowserBlocked() {
  return (
    <main
      style={{
        minHeight: "100vh",
        display: "grid",
        placeItems: "center",
        margin: 0,
        background: "#111",
        color: "#eee",
        font: "14px system-ui, sans-serif",
        textAlign: "center",
      }}
    >
      <div>
        <h1 style={{ margin: "0 0 8px", fontSize: 22 }}>Pictorial 0.1.1</h1>
        <p style={{ margin: 0, color: "#aaa" }}>
          Это приложение можно запускать только через Pictorial.exe.
        </p>
      </div>
    </main>
  );
}

function Root() {
  if (!isTauriRuntime()) return <BrowserBlocked />;
  return <App />;
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<Root />);
