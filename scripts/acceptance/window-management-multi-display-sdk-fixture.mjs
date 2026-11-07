import React from "react";
import { Action, ActionPanel, List, LocalStorage, WindowManagement } from "@raycast/api";

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const key = "window-management-multi-display";

export default function Command() {
  const acknowledged = React.useRef(0);
  React.useEffect(() => {
    (async () => {
      const fixture = (await WindowManagement.getWindowsOnActiveDesktop())
        .find((item) => item.title === "XCast Window Management Owned Fixture");
      if (!fixture || typeof fixture.bounds !== "object") throw new Error("owned fixture not found");
      const before = fixture.bounds;
      const desktops = await WindowManagement.getDesktops();
      const targets = [...__MULTI_DISPLAY_TARGETS__, before];
      for (let index = 0; index < targets.length; index++) {
        await LocalStorage.setItem(`${key}-progress`, `moving:${index}`);
        await WindowManagement.setWindowBounds({ id: fixture.id, bounds: targets[index] });
        await LocalStorage.setItem(`${key}-progress`, `reading:${index}`);
        let after;
        let matched = false;
        for (let attempt = 0; attempt < 10; attempt++) {
          after = (await WindowManagement.getWindowsOnActiveDesktop()).find((item) => item.id === fixture.id);
          await LocalStorage.setItem(`${key}-last-read`, JSON.stringify({ index, attempt, target: targets[index], after }));
          if (after && typeof after.bounds === "object" && ["x", "y"].every((v) => Math.abs(after.bounds.position[v] - targets[index].position[v]) <= 2)
              && ["width", "height"].every((v) => Math.abs(after.bounds.size[v] - targets[index].size[v]) <= 2)) {
            matched = true;
            break;
          }
          await wait(200);
        }
        if (!matched) throw new Error(`stage ${index} bounds did not match after 10 reads`);
        await LocalStorage.setItem(key, JSON.stringify({ index, before, target: targets[index], after, desktops }));
        await LocalStorage.setItem(`${key}-progress`, `waiting:${index}`);
        for (let attempt = 0; attempt < 300; attempt++) {
          if (acknowledged.current > index) break;
          await wait(200);
        }
        if (acknowledged.current <= index) throw new Error(`stage ${index} was not acknowledged`);
      }
      await LocalStorage.setItem(`${key}-done`, "true");
    })().catch(async (error) => { await LocalStorage.setItem(`${key}-error`, String(error)); });
  }, []);
  const actions = React.createElement(ActionPanel, null,
    React.createElement(Action, { title: "Next", onAction: () => {
      acknowledged.current++;
      void LocalStorage.setItem(`${key}-ack`, acknowledged.current);
    } }));
  return React.createElement(List, null, React.createElement(List.Item, { title: "Window Management multi-display acceptance", actions }));
}
