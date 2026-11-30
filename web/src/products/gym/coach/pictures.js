import { preparePicture } from '../../../platform/agent/pictures.js';
import { CoachTurnBounds } from '../domain/coach/conversation.js';
import { PictureCopy } from '../domain/coach/turn.js';
import { t } from '../i18n/index.js';

// A file the browser cannot read as a picture, or cannot fit within a copy's bounds: the person's to choose again, no fault.
export class PictureRefused extends Error {
  constructor() { super(t('gym.coach.photo.unsupported')); this.name = 'PictureRefused'; }
}

// A picture chosen for Coach, as the browser keeps it (gym Coach on the AI service §5): the original within
// `PICTURE_EDGE` and `PICTURE_BYTES`, and the model copy, the one that leaves the browser, within its own bounds.
export async function prepareCoachPicture(file) {
  const { original, model } = await preparePicture(file, {
    original: { edge: CoachTurnBounds.pictureEdge, bytes: CoachTurnBounds.pictureBytes },
    model: { edge: CoachTurnBounds.modelPictureEdge, bytes: CoachTurnBounds.modelPictureBytes },
    refused: () => new PictureRefused(),
  });
  const copy = ({ mediaType, width, height, data }) => new PictureCopy(mediaType, width, height, data);
  return { original: copy(original), model: copy(model) };
}
