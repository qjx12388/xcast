// Loaded by window-management.py when the launcher-side SDK path is enabled.
// The test intentionally targets the owned AppKit fixture by title.
import React from "react";
import { List, LocalStorage, WindowManagement } from "@raycast/api";

export default function Command() {
  const [status, setStatus] = React.useState("Window Management SDK running");
  React.useEffect(() => {
    let cancelled = false;
    (async () => {
      const windows = await WindowManagement.getWindowsOnActiveDesktop();
      const fixture = windows.find((item) => item.title === "XCast Window Management Owned Fixture");
      if (!fixture || typeof fixture.bounds === "string") throw new Error("owned fixture not found or fullscreen");
      const before = fixture.bounds;
      const beforeDesktop = fixture.desktopId;
      await WindowManagement.setWindowBounds({
        id: fixture.id,
        desktopId: fixture.desktopId,
        bounds: { position: { x: before.position.x + 40, y: before.position.y + 40 } },
      });
      const after = (await WindowManagement.getWindowsOnActiveDesktop()).find((item) => item.id === fixture.id);
      const result = { before, beforeDesktop, after };
      await LocalStorage.setItem("window-management-sdk", JSON.stringify(result));
      if (!cancelled) setStatus(`Window Management ${JSON.stringify(result)}`);
    })().catch(async (error) => {
      await LocalStorage.setItem("window-management-sdk-error", String(error));
      if (!cancelled) setStatus(`Window Management ERROR ${error.message}`);
    });
    return () => { cancelled = true; };
  }, []);
  return React.createElement(List, null, React.createElement(List.Item, { title: status }));
}
