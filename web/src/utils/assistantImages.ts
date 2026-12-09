/** Pictures for the assistant chat: scaled down and sent as JPEG, like the Android app. */

/** At most this many pictures go with one message (the server's limit). */
export const MAX_PICTURES = 4;
/** Models see about this many pixels along the long side; more only costs time. */
export const MAX_SIDE = 1568;

export interface ChatPicture {
  mediaType: string;
  /** Base64 without the `data:` prefix. */
  data: string;
  /** A `data:` URL for the preview. */
  preview: string;
}

/** The size that fits within `max` on the long side, keeping the shape. */
export function fitSize(width: number, height: number, max = MAX_SIDE) {
  const long = Math.max(width, height, 1);
  const scale = Math.min(1, max / long);
  return {
    width: Math.max(1, Math.round(width * scale)),
    height: Math.max(1, Math.round(height * scale)),
  };
}

/** Reads a picture file (or a pasted image), scales it and encodes it as JPEG. */
export async function toChatPicture(file: Blob): Promise<ChatPicture> {
  if (!file.type.startsWith("image/")) throw new Error();
  const bitmap = await createImageBitmap(file);
  try {
    const { width, height } = fitSize(bitmap.width, bitmap.height);
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext("2d");
    if (!context) throw new Error();
    // JPEG has no transparency: put transparent pictures (screenshots, logos) on white.
    context.fillStyle = "#fff";
    context.fillRect(0, 0, width, height);
    context.drawImage(bitmap, 0, 0, width, height);
    const url = canvas.toDataURL("image/jpeg", 0.85);
    const data = url.slice(url.indexOf(",") + 1);
    if (!url.startsWith("data:image/jpeg;base64,") || !data) throw new Error();
    return { mediaType: "image/jpeg", data, preview: url };
  } finally {
    bitmap.close();
  }
}
