import type { components } from "../api/schema";

type Version = components["schemas"]["Version"];

const STEREO_LABELS: Record<string, string> = {
  sbs: "3D SBS",
  half_sbs: "3D Half-SBS",
  ou: "3D OU",
  half_ou: "3D Half-OU",
};

const PROJECTION_LABELS: Record<string, string> = {
  equirect_180: "180°",
  equirect_360: "360°",
};

/** Badges for a 3D or 180°/360° version, e.g. `["3D Half-SBS"]` or `["180°", "3D SBS"]`. */
export function layoutBadges(
  version: Pick<Version, "stereoMode" | "projection"> | undefined,
): string[] {
  const badges: string[] = [];
  const projection = version?.projection && PROJECTION_LABELS[version.projection];
  if (projection) badges.push(projection);
  const stereo = version?.stereoMode && STEREO_LABELS[version.stereoMode];
  if (stereo) badges.push(stereo);
  return badges;
}
