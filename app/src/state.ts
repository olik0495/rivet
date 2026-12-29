import type { Info, Me } from "./types";

export const state: { me: Me | null; info: Info } = { me: null, info: null as unknown as Info };
/** Sound is shared by every video. Browsers only allow it after a tap, so each
 *  session starts muted. */
export const player = { muted: true };
export const calm = matchMedia("(prefers-reduced-motion: reduce)");
export const APP = "Rivet";
