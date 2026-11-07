import React from "react";
import { List, LocalStorage, WindowManagement } from "@raycast/api";

const wait = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

export default function Command() {
  const [status, setStatus] = React.useState("Window Management cross-Space SDK running");
  React.useEffect(() => {
    let cancelled = false;
    (async () => {
      const windows = await WindowManagement.getWindowsOnActiveDesktop();
      const fixture = windows.find((item) => item.title === "XCast Window Management Owned Fixture");
      if (!fixture || typeof fixture.bounds === "string") throw new Error("owned fixture not found or fullscreen");
      const desktops = await WindowManagement.getDesktops();
      const targets = desktops.filter((desktop) => desktop.id !== fixture.desktopId && desktop.type !== "fullscreen");
      const source = desktops.find((desktop) => desktop.id === fixture.desktopId);
      const preferInactive = false; // Set only by the serial acceptance harness.
      const target = preferInactive
        ? targets.find((desktop) => !desktop.active && desktop.screenId === source.screenId)
        : targets.find((desktop) => desktop.active) || targets[0];
      if (!target) {
        await LocalStorage.setItem("window-management-cross-space", JSON.stringify({ skipped: "fewer than two usable Spaces" }));
        return;
      }
      const before = fixture.bounds;
      await WindowManagement.setWindowBounds({ id: fixture.id, desktopId: target.id });
      await LocalStorage.setItem("window-management-cross-space-pending", JSON.stringify({
        id: fixture.id,
        sourceDesktop: fixture.desktopId,
        targetDesktop: target.id,
        targetActive: target.active,
        before,
      }));
      // Give the acceptance harness time to inspect the inactive destination.
      await wait(preferInactive ? 15000 : 5000);
      await WindowManagement.setWindowBounds({ id: fixture.id, desktopId: fixture.desktopId, bounds: before });
      const restored = (await WindowManagement.getWindowsOnActiveDesktop()).find((item) => item.id === fixture.id);
      const result = { id: fixture.id, sourceDesktop: fixture.desktopId, targetDesktop: target.id, before, restored };
      await LocalStorage.setItem("window-management-cross-space", JSON.stringify(result));
      if (!cancelled) setStatus(`Window Management cross-Space ${JSON.stringify(result)}`);
    })().catch(async (error) => {
      await LocalStorage.setItem("window-management-cross-space-error", String(error));
      if (!cancelled) setStatus(`Window Management cross-Space ERROR ${error.message}`);
    });
    return () => { cancelled = true; };
  }, []);
  return React.createElement(List, null, React.createElement(List.Item, { title: status }));
}
