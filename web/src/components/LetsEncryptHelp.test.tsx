import { render } from "solid-js/web";
import { afterEach, expect, it } from "vitest";
import LetsEncryptHelp from "./LetsEncryptHelp";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
});
const show = (challenge: "http" | "duckdns", port: number) => {
  dispose = render(() => <LetsEncryptHelp challenge={challenge} port={port} />, document.body);
  return document.body.textContent ?? "";
};

it("explains port 80 verification and its limits", () => {
  const text = show("http", 8443);
  expect(text).toContain("forwards external TCP port 80");
  expect(text).toContain("tplinkdns.com");
  expect(text).toContain("Port 80 taken by a reverse proxy");
  expect(text).toContain("forward the HTTPS port (8443)");
  expect(text).not.toContain("token from your account page");
});

it("explains DuckDNS verification without port forwarding", () => {
  const text = show("duckdns", 18443);
  expect(text).toContain("ending in .duckdns.org");
  expect(text).toContain("token from your account page");
  expect(text).toContain("also works behind CGNAT");
  expect(text).toContain("one TXT record per name");
  expect(text).toContain("forward the HTTPS port (18443)");
  expect(text).not.toContain("forwards external TCP port 80");
  const link = [...document.querySelectorAll("a")].find(
    (a) => a.textContent === "Open duckdns.org",
  );
  expect(link?.getAttribute("href")).toBe("https://www.duckdns.org/");
});
