export type { BackendEvents, ChatTarget, ConnectParams, Devices, EditChannel, Hotkeys, IdentityEntry, NewChannel } from "./types";

export interface VoiceSettingsPayload {
  mode: "ptt" | "vad" | "always";
  vadThreshold: number;
  inputGain: number;
  outputGain: number;
}
