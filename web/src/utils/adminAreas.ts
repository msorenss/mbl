import type { AppIconName } from "../components/ui/AppIcon";

/** Every admin area, so the overview doubles as the admin menu on phones. */
export const ADMIN_AREAS: { href: string; icon: AppIconName; title: string; text: string }[] = [
  {
    href: "/admin/settings",
    icon: "settings",
    title: "serverSettings",
    text: "Name, updates, metadata, sign-in email and integrations",
  },
  {
    href: "/admin/users",
    icon: "users",
    title: "users",
    text: "Accounts, profiles, invitations and library access",
  },
  {
    href: "/admin/livetv",
    icon: "livetv",
    title: "Live TV & DVR",
    text: "Tuners, IPTV playlists, guides and virtual channels",
  },
  {
    href: "/admin/plugins",
    icon: "plugins",
    title: "Plugins",
    text: "Installed plugins, the catalogue and online sources",
  },
  {
    href: "/admin/ai",
    icon: "ai-agents",
    title: "AI",
    text: "The assistant, agents, engines, models and voices",
  },
  {
    href: "/admin/hardware",
    icon: "hardware",
    title: "Hardware & transcoding",
    text: "Encoders, the NPU, self-tests, workers and storage nodes",
  },
  {
    href: "/admin/network",
    icon: "remote",
    title: "Network & remote access",
    text: "Away from home, HTTPS, linked servers, DLNA and Cast",
  },
  {
    href: "/admin/logs",
    icon: "logs",
    title: "diagnosticLogs",
    text: "Server events, API errors and Cast diagnostics",
  },
];
