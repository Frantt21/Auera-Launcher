import moveSrc from "../../../assets/sound_effect/tap_01.wav";
import confirmSrc from "../../../assets/sound_effect/button.wav";
import backSrc from "../../../assets/sound_effect/transition_down.wav";
import typeSrc from "../../../assets/sound_effect/type_01.wav";

const SOURCES = {
  move: { src: moveSrc, volume: 0.22 },
  confirm: { src: confirmSrc, volume: 0.32 },
  back: { src: backSrc, volume: 0.28 },
  type: { src: typeSrc, volume: 0.18 },
};

const cache = new Map();

export function playSound(name) {
  const entry = SOURCES[name];
  if (!entry) return;
  let audio = cache.get(name);
  if (!audio) {
    audio = new Audio(entry.src);
    audio.preload = "auto";
    cache.set(name, audio);
  }
  try {
    if (!audio.paused) audio.currentTime = 0;
    audio.volume = entry.volume;
    const played = audio.play();
    if (played?.catch) played.catch(() => {});
  } catch {
    // El navegador puede bloquear el audio; la navegación debe seguir igual.
  }
}
