import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import PluginUpdate from "./PluginUpdate";
import { ytdlpUpdateCommands } from "./WebTvSetupGuide";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.textContent = "";
  vi.restoreAllMocks();
});
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const answer = (data: object) =>
  ({
    data: { address: "", reachable: true, tokenAccepted: true, ...data },
    response: new Response(),
  }) as never;

it("gives the update commands until the plugin is new", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValueOnce(
      answer({
        version: "0.4.0",
        latestVersion: "0.5.0",
        updateAvailable: true,
        manifestChanged: false,
      }),
    )
    .mockResolvedValueOnce(
      answer({
        version: "0.5.0",
        latestVersion: "0.5.0",
        updateAvailable: false,
        manifestChanged: true,
      }),
    );
  const onChanged = vi.fn();
  dispose = render(() => createComponent(PluginUpdate, { onChanged }), document.body);
  await tick();
  expect(document.body.textContent).toContain("0.4.0 → 0.5.0");
  expect(onChanged).not.toHaveBeenCalled();
  [...document.querySelectorAll("button")]
    .find((b) => b.textContent?.includes("Check again"))
    ?.click();
  await tick();
  expect(post).toHaveBeenCalledTimes(2);
  expect(onChanged).toHaveBeenCalledTimes(1);
  expect(document.body.textContent).toBe("");
});

it("updates in the plugin's own folder and leaves its token alone", () => {
  for (const platform of ["windows", "mac", "linux"] as const) {
    const commands = ytdlpUpdateCommands(platform);
    expect(commands).toContain("com.docker.compose.project.working_dir");
    expect(commands).toContain("docker compose build --pull --no-cache");
    expect(commands).not.toContain("MBL_PLUGIN_TOKEN");
    expect(commands).not.toContain(".env");
  }
});
