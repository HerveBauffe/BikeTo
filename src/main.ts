import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import { pendingLogin, takeTicketFromUrl } from "./lib/garmin";
import { go } from "./lib/stores/router.svelte";

// Back from the in-app Garmin sign-in: finish it and open Settings.
pendingLogin.promise = takeTicketFromUrl();
if (pendingLogin.promise) go("settings", false, "garmin");

const app = mount(App, { target: document.getElementById("app")! });

export default app;
