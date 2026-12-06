<script>
  import map from "../assets/gamepad-map.png";

  export let button = "";
  export let family = "generic";
  export let size = 26;

  const SPRITES = {
    xbox: {
      south: [0, 0],
      east: [0, 1],
      west: [0, 2],
      north: [0, 3],
      left_trigger: [0, 4],
      right_trigger: [0, 5],
      left_trigger2: [0, 6],
      right_trigger2: [0, 7],
      left_thumb: [0, 8],
      right_thumb: [0, 9],
      start: [2, 5],
      select: [2, 6],
      mode: [2, 5],
    },
    playstation: {
      south: [3, 0],
      east: [3, 1],
      west: [3, 2],
      north: [3, 3],
      left_trigger: [3, 4],
      right_trigger: [3, 5],
      left_trigger2: [3, 6],
      right_trigger2: [3, 7],
      left_thumb: [3, 8],
      right_thumb: [3, 9],
      start: [5, 5],
      select: [5, 7],
      mode: [5, 5],
    },
    nintendo: {
      south: [6, 0],
      east: [6, 1],
      west: [6, 2],
      north: [6, 3],
      left_trigger: [6, 4],
      right_trigger: [6, 5],
      left_trigger2: [6, 6],
      right_trigger2: [6, 7],
      left_thumb: [6, 8],
      right_thumb: [6, 9],
      start: [8, 5],
      select: [8, 6],
      mode: [8, 5],
    },
  };
  SPRITES.generic = SPRITES.xbox;

  $: sprite = SPRITES[family]?.[button] ?? SPRITES.generic[button];
  $: style = sprite
    ? `width:${size}px;height:${size}px;background-image:url(${map});background-size:${size * 10}px ${size * 10}px;background-position:${-sprite[1] * size}px ${-sprite[0] * size}px;`
    : `width:${size}px;height:${size}px;`;
</script>

<span class="gamepad-sprite" style={style} aria-hidden="true"></span>
