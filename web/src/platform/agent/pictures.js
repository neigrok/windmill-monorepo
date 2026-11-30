// A picture chosen for a Coach, as the browser prepares it: the original and the model copy, the one that leaves the
// browser, each a JPEG the canvas draws again over white, scaled down until it fits its bounds. The product gives the
// bounds of each copy and the error a file it cannot read as a picture, or cannot fit, is refused with.

/** @typedef {{ edge: number, bytes: number }} PictureBounds the longest edge in pixels and the encoded bytes a copy may reach */
/** @typedef {{ mediaType: string, width: number, height: number, data: string }} PreparedCopy one copy: its media type, its size in pixels and its bytes in base64 */

async function base64(blob) {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let text = '';
  for (let at = 0; at < bytes.length; at += 0x8000) text += String.fromCharCode(...bytes.subarray(at, at + 0x8000));
  return btoa(text);
}

async function copyWithin(bitmap, { edge, bytes }, refused) {
  const scale = Math.min(1, edge / Math.max(bitmap.width, bitmap.height));
  for (let quality = 0.9, shrink = 1; quality > 0.3; quality -= 0.15, shrink *= 0.85) {
    const width = Math.max(1, Math.floor(bitmap.width * scale * shrink));
    const height = Math.max(1, Math.floor(bitmap.height * scale * shrink));
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext('2d');
    if (!context) break;
    context.fillStyle = '#ffffff';
    context.fillRect(0, 0, width, height);
    context.drawImage(bitmap, 0, 0, width, height);
    const blob = await new Promise((resolve) => canvas.toBlob(resolve, 'image/jpeg', quality));
    if (blob && blob.size <= bytes) return Object.freeze({ mediaType: 'image/jpeg', width, height, data: await base64(blob) });
  }
  throw refused();
}

/**
 * @param {Blob} file
 * @param {{ original: PictureBounds, model: PictureBounds, refused: () => Error }} product
 * @returns {Promise<{ original: PreparedCopy, model: PreparedCopy }>}
 */
export async function preparePicture(file, { original, model, refused }) {
  let bitmap;
  try { bitmap = await createImageBitmap(file); }
  catch { throw refused(); }
  try {
    return { original: await copyWithin(bitmap, original, refused), model: await copyWithin(bitmap, model, refused) };
  } finally {
    bitmap.close();
  }
}

// A copy as an image the page can draw.
/** @param {{ mediaType: string, data: string }} copy */
export function pictureSource(copy) {
  return `data:${copy.mediaType};base64,${copy.data}`;
}
