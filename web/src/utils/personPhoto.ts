/** A cast or crew member's photo, sized and cached by MBL (only when the credit's `photo` is set). */
export function personPhotoUrl(id: number, width: number): string {
  return `/api/v1/people/${id}/photo?w=${width}`;
}
