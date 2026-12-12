import moveSrc from "../../../assets/sound_effect/select.wav?no-inline";
import confirmSrc from "../../../assets/sound_effect/button.wav?no-inline";
import backSrc from "../../../assets/sound_effect/transition_down.wav?no-inline";
import typeSrc from "../../../assets/sound_effect/type_01.wav?no-inline";
import { navLog } from "./navlog";

const SOURCES = {
  move: { src: moveSrc, volume: 0.22 },
  confirm: { src: confirmSrc, volume: 0.32 },
  back: { src: backSrc, volume: 0.28 },
  type: { src: typeSrc, volume: 0.18 },
};

const cache = new Map();
let enabled = true;

export function setSoundEnabled(value) {
  enabled = Boolean(value);
}

export function playSound(name) {
  if (!enabled) return;
  const entry = SOURCES[name];
  if (!entry) return;
  let audio = cache.get(name);
  if (!audio) {
    audio = new Audio(entry.src);
    audio.preload = "auto";
    cache.set(name, audio);
  }
  try {
    audio.pause();
    audio.currentTime = 0;
    audio.volume = entry.volume;
    const played = audio.play();
    if (played?.catch) {
      played.catch((error) => navLog("sound:error", `${name} ${error?.name ?? error}`));
    }
  } catch (error) {
    navLog("sound:error", `${name} ${error?.message ?? error}`);
  }
}
