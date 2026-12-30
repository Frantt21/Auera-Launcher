import { mount } from "svelte";
import "./app.css";
import OverlayMenu from "./OverlayMenu.svelte";

const app = mount(OverlayMenu, { target: document.getElementById("overlay-menu") });
export default app;
