import { render } from "solid-js/web";
import { afterEach, expect, it, vi } from "vitest";
import client from "../api/client";
import EmailAccount from "./EmailAccount";
import { ForgotPassword } from "./ForgotPassword";
import ServerSwitcher from "./ServerSwitcher";

let dispose: (() => void) | undefined;
afterEach(() => {
  dispose?.();
  document.body.innerHTML = "";
  vi.restoreAllMocks();
});
const tick = () => new Promise((r) => setTimeout(r, 0));
const button = (text: string) =>
  [...document.querySelectorAll("button")].find(
    (b) => b.textContent?.trim() === text,
  ) as HTMLButtonElement;
const type = (input: HTMLInputElement, value: string) => {
  input.value = value;
  input.dispatchEvent(new InputEvent("input", { bubbles: true }));
};

it("saves an address, confirms it with the emailed code and turns on sign-in codes", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { verified: false, twoFactor: false, available: true },
    response: new Response(),
  } as never);
  const put = vi.spyOn(client, "PUT").mockImplementation((async (path: string) =>
    path.endsWith("/two-factor")
      ? {
          data: { email: "anna@example.se", verified: true, twoFactor: true, available: true },
          response: new Response(),
        }
      : {
          data: { email: "anna@example.se", verified: false, twoFactor: false, available: true },
          response: new Response(),
        }) as never);
  const post = vi.spyOn(client, "POST").mockResolvedValue({
    data: { email: "anna@example.se", verified: true, twoFactor: false, available: true },
    response: new Response(),
  } as never);
  dispose = render(() => <EmailAccount />, document.body);
  await tick();
  type(document.querySelector('input[type="email"]') as HTMLInputElement, "anna@example.se");
  button("Save").click();
  await tick();
  expect(put).toHaveBeenCalledWith("/api/v1/users/me/email", {
    body: { email: "anna@example.se" },
  });
  expect(document.body.textContent).toContain("A confirmation code was sent");
  type(document.querySelector('input[autocomplete="one-time-code"]') as HTMLInputElement, "123456");
  button("Confirm").click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/users/me/email/verify", {
    body: { code: "123456" },
  });
  expect(document.body.textContent).toContain("Address confirmed.");
  type(document.querySelector('input[type="password"]') as HTMLInputElement, "secret-pass");
  button("Turn on").click();
  await tick();
  expect(put).toHaveBeenLastCalledWith("/api/v1/users/me/email/two-factor", {
    body: { enabled: true, password: "secret-pass" },
  });
  expect(button("Turn off")).toBeTruthy();
});

it("says so when the server cannot send email", async () => {
  vi.spyOn(client, "GET").mockResolvedValue({
    data: { verified: false, twoFactor: false, available: false },
    response: new Response(),
  } as never);
  dispose = render(() => <EmailAccount />, document.body);
  await tick();
  expect(document.body.textContent).toContain("This server cannot send email yet.");
});

it("asks for a reset link and answers the same whoever it is", async () => {
  const post = vi
    .spyOn(client, "POST")
    .mockResolvedValue({ response: new Response(null, { status: 202 }) } as never);
  dispose = render(
    () => <ForgotPassword initialLogin="anna" onClose={() => undefined} />,
    document.body,
  );
  button("Email me a reset link").click();
  await tick();
  expect(post).toHaveBeenCalledWith("/api/v1/auth/forgot-password", { body: { login: "anna" } });
  expect(document.body.textContent).toContain("a link to choose a new password is on its way");
});

it("lists this server's addresses, linked servers and saved ones, and saves a new one", async () => {
  vi.spyOn(client, "GET").mockImplementation((async (path: string) => {
    if (path === "/api/v1/system/endpoints")
      return {
        data: {
          serverId: "x",
          version: "1",
          lanUrls: [window.location.origin, "http://192.168.1.5:8420"],
          tailnetUrls: [],
        },
        response: new Response(),
      };
    if (path === "/api/v1/linked-servers/names")
      return {
        data: [{ id: "a", name: "Cabin", url: "http://10.0.0.2:8420", shared: true }],
        response: new Response(),
      };
    return {
      data: { savedServers: [{ name: "Work", url: "https://mbl.example.com" }] },
      response: new Response(),
    };
  }) as never);
  const patch = vi.spyOn(client, "PATCH").mockResolvedValue({
    data: {
      savedServers: [
        { name: "Work", url: "https://mbl.example.com" },
        { name: "Mum", url: "http://192.168.2.9:8420" },
      ],
    },
    response: new Response(),
  } as never);
  dispose = render(() => <ServerSwitcher />, document.body);
  await tick();
  const text = document.body.textContent ?? "";
  expect(text).toContain("You are here");
  expect(text).toContain("http://192.168.1.5:8420");
  expect(text).toContain("Cabin");
  expect(text).toContain("https://mbl.example.com");
  const inputs = document.querySelectorAll("form input");
  type(inputs[0] as HTMLInputElement, "Mum");
  type(inputs[1] as HTMLInputElement, "192.168.2.9:8420");
  button("Add server").click();
  await tick();
  expect(patch).toHaveBeenCalledWith("/api/v1/users/me/preferences", {
    body: {
      savedServers: [
        { name: "Work", url: "https://mbl.example.com" },
        { name: "Mum", url: "http://192.168.2.9:8420" },
      ],
    },
  });
  expect(document.body.textContent).toContain("Mum");
});

it("shows a Quick Connect code with its QR code and signs in once another device approves", async () => {
  const { QuickConnectSignIn } = await import("./QuickConnectSignIn");
  vi.useFakeTimers();
  vi.spyOn(globalThis, "fetch").mockResolvedValue(
    new Response("<svg/>", { headers: { "content-type": "image/svg+xml" } }),
  );
  URL.createObjectURL = vi.fn(() => "blob:qr");
  URL.revokeObjectURL = vi.fn();
  let approved = false;
  vi.spyOn(client, "POST").mockImplementation((async (path: string) =>
    path.endsWith("/poll")
      ? {
          data: approved ? { authorized: true, token: "tok" } : { authorized: false },
          response: new Response(),
        }
      : {
          data: { code: "123456", secret: "s", expiresInSecs: 600 },
          response: new Response(),
        }) as never);
  const signedIn = vi.fn();
  dispose = render(
    () => <QuickConnectSignIn onSignedIn={signedIn} onClose={() => undefined} />,
    document.body,
  );
  await vi.advanceTimersByTimeAsync(0);
  expect(document.body.textContent).toContain("123456");
  expect((document.querySelector("img") as HTMLImageElement).src).toBe("blob:qr");
  await vi.advanceTimersByTimeAsync(2100);
  expect(signedIn).not.toHaveBeenCalled();
  approved = true;
  await vi.advanceTimersByTimeAsync(2100);
  expect(signedIn).toHaveBeenCalledWith("tok");
  vi.useRealTimers();
});
