<script>
  import {
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Circle,
    Folder,
    Gamepad2,
    Gauge,
    Heart,
    Image,
    Info,
    LayoutGrid,
    Minus,
    Play,
    Plus,
    Search,
    Settings,
    SlidersHorizontal,
    Square,
    Star,
    Wine,
    X,
    Zap,
  } from "@lucide/svelte";

  let { name = "circle", size = 18 } = $props();

  const icons = {
    search: Search,
    settings: Settings,
    play: Play,
    plus: Plus,
    heart: Heart,
    star: Star,
    close: X,
    min: Minus,
    max: Square,
    stop: Square,
    check: Check,
    back: ChevronLeft,
    next: ChevronRight,
    chevron: ChevronDown,
    folder: Folder,
    gamepad: Gamepad2,
    library: LayoutGrid,
    info: Info,
    image: Image,
    sliders: SlidersHorizontal,
    wine: Wine,
    zap: Zap,
    gauge: Gauge,
  };

  let Component = $derived(icons[name] ?? Circle);
</script>

<Component {size} strokeWidth={2} />
