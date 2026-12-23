// Rechnet abseits der Oberfläche, damit die Kamera flüssig bleibt.
import { clean, findSheet, flatten, rotate } from './scan.js';

/** Bildpunkte eines Fotos, höchstens `side` an der langen Seite */
async function pixels(photo, side) {
  const image = await createImageBitmap(photo, { imageOrientation: 'from-image' }), scale = Math.min(1, side / Math.max(image.width, image.height));
  const canvas = new OffscreenCanvas(Math.round(image.width * scale), Math.round(image.height * scale)), pen = canvas.getContext('2d', { willReadFrequently: true });
  pen.drawImage(image, 0, 0, canvas.width, canvas.height);
  image.close();
  return pen.getImageData(0, 0, canvas.width, canvas.height);
}

async function jpeg({ data, width, height }, quality) {
  const canvas = new OffscreenCanvas(width, height);
  canvas.getContext('2d').putImageData(new ImageData(data, width, height), 0, 0);
  return canvas.convertToBlob({ type: 'image/jpeg', quality });
}

const jobs = {
  look: ({ image }) => findSheet(image, 180),
  find: async ({ photo }) => findSheet(await pixels(photo, 1000)),
  small: async ({ photo }) => jpeg(await pixels(photo, 1400), 0.85),
  page: async ({ photo, corners, turn, mode }) => {
    let image = await pixels(photo, 3400);
    if (corners) image = flatten(image, corners);
    else if (Math.max(image.width, image.height) > 2400) image = await pixels(photo, 2400);
    return jpeg(rotate(clean(image, mode), turn), 0.82);
  },
};

onmessage = async ({ data: { id, job, ...rest } }) => {
  try { postMessage({ id, done: await jobs[job](rest) }); }
  catch (error) { postMessage({ id, failed: String(error?.message || error) }); }
};
