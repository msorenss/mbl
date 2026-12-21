import { describe, expect, it } from "vitest";
import {
  dockerCommand,
  guessPlatform,
  randomSecret,
  searxngCommands,
  ytdlpCommands,
} from "./WebTvSetupGuide";

describe("WebTV setup guide", () => {
  it("makes 64-character hex secrets that differ", () => {
    const a = randomSecret();
    expect(a).toMatch(/^[0-9a-f]{64}$/);
    expect(randomSecret()).not.toBe(a);
  });

  it("guesses the platform from the browser", () => {
    expect(guessPlatform("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("windows");
    expect(guessPlatform("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)")).toBe("mac");
    expect(guessPlatform("Mozilla/5.0 (X11; Linux x86_64)")).toBe("linux");
  });

  it("gives Linux a Docker command and the others Docker Desktop", () => {
    expect(dockerCommand("linux")).toContain("get.docker.com");
    expect(dockerCommand("windows")).toBeNull();
  });

  it("puts the token and secret into the commands for each platform", () => {
    const win = ytdlpCommands("windows", "tok123");
    expect(win).toContain('"MBL_PLUGIN_TOKEN=tok123" | Set-Content -Encoding ascii .env');
    expect(win).toContain("curl.exe");
    const nix = ytdlpCommands("linux", "tok123");
    expect(nix).toContain('echo "MBL_PLUGIN_TOKEN=tok123" > .env');
    expect(nix).toContain("docker compose up -d --build");
    expect(searxngCommands("mac", "s3cret")).toContain("s/change-me/s3cret/");
    expect(searxngCommands("windows", "s3cret")).toContain("-replace 'change-me','s3cret'");
  });
});
