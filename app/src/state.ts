import type { Info, Me } from "./types";

export const state: { me: Me | null; info: Info } = { me: null, info: null as unknown as Info };
export const APP = "Rivet";
