import React from "react";
import { List, LocalStorage, WindowManagement } from "@raycast/api";

const wait = (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds));

export default function Command() {
  const [status, setStatus] = React.useState("Window Management fullscreen SDK running");
  React.useEffect(() => {
    let cancelled = false;
    (async () => {
      const fixture = (await WindowManagement.getWindowsOnActiveDesktop())
        .find((item) => item.title === "XCast Window Management Owned Fixture");
      if (!fixture || typeof fixture.bounds === "string") throw new Error("owned fixture not found or already fullscreen");
      const before = fixture.bounds;
      await WindowManagement.setWindowBounds({ id: fixture.id, bounds: "fullscreen" });
      let fullscreen;
      for (let i = 0; i < 100; i++) {
        fullscreen = (await WindowManagement.getWindowsOnActiveDesktop()).find((item) => item.id === fixture.id);
        if (fullscreen?.bounds === "fullscreen") break;
        await wait(200);
      }
      if (fullscreen?.bounds !== "fullscreen") throw new Error("SDK did not observe fullscreen");
      let invalidDesktopRejected = false;
      try {
        await WindowManagement.setWindowBounds({ id: fixture.id, desktopId: "space:18446744073709551615", bounds: before });
      } catch (error) {
        if (!String(error).includes("desktop is unavailable")) throw error;
        invalidDesktopRejected = true;
      }
      if (!invalidDesktopRejected) throw new Error("invalid desktop was accepted");
      const afterRejectedMove = (await WindowManagement.getWindowsOnActiveDesktop()).find((item) => item.id === fixture.id);
      if (afterRejectedMove?.bounds !== "fullscreen") throw new Error("rejected desktop move exited fullscreen");
      await LocalStorage.setItem("window-management-fullscreen-pending", JSON.stringify({ id: fixture.id, before, fullscreen, invalidDesktopRejected }));
      await wait(10000);
      await WindowManagement.setWindowBounds({ id: fixture.id, bounds: before });
      let restored;
      for (let i = 0; i < 100; i++) {
        restored = (await WindowManagement.getWindowsOnActiveDesktop()).find((item) => item.id === fixture.id);
        if (restored && typeof restored.bounds === "object") break;
        await wait(200);
      }
      if (!restored || typeof restored.bounds !== "object") throw new Error("SDK did not observe restored bounds");
      const result = { id: fixture.id, before, fullscreen, restored, invalidDesktopRejected };
      await LocalStorage.setItem("window-management-fullscreen", JSON.stringify(result));
      if (!cancelled) setStatus(`Window Management fullscreen ${JSON.stringify(result)}`);
    })().catch(async (error) => {
      await LocalStorage.setItem("window-management-fullscreen-error", String(error));
      if (!cancelled) setStatus(`Window Management fullscreen ERROR ${error.message}`);
    });
    return () => { cancelled = true; };
  }, []);
  return React.createElement(List, null, React.createElement(List.Item, { title: status }));
}
