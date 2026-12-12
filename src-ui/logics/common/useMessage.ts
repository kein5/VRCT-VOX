import {
    uiRefs,
    updateStore_MessageLogs,
    updateStore_MessageInputValue,
    useStore_MessageLogs,
    useStore_MessageInputValue,
    Atom_MessageLogs,
} from "@store";
import type { AtomState } from "@store";

import { getDefaultStore } from "jotai";
import i18next from "i18next";
import { realtimeStateAtom, realtimeRetiredAtom } from "../transcription/useRealtimeASR";
import { applyRealtimeCaption, heldCaptionText } from "../transcription/realtimeCaptionState";
import type { CaptionMessage, MessageLogContent, MessageLogRow, RealtimeCaptionPayload } from "../transcription/realtimeCaptionState";
import { keepRecentLogs } from "./messageLogLimit";
import { registerReceivers } from "../state/domainReceivers.ts";
import { logNoticeWords } from "../errors/errorText.ts";

import { sendCommand } from "./ipcClient.ts";

// A message of the backend for the log: the user's own (sent) or someone else's (received).
// The texts are declared as the core sends them (docs/spec/data-and-persistence.md,
// 「メッセージ」), held to their shape where they come in (logics/ipc/codecs/messages.ts): the log
// draws each text and maps its readings.
export interface BackendMessage {
    id?: string;
    source?: unknown;
    original?: CaptionMessage;
    translations?: CaptionMessage[];
    delivery_reason?: unknown;
    // A whole row's text at once, which replaces the row's own.
    messages?: MessageLogContent;
}

// A new message carries its original text; an answer to a send can leave it out.
export type NewBackendMessage = BackendMessage & { original: CaptionMessage };

// A notice for the log: a recognition failure or a filtered word. `error_code` and `cause`
// name a locale text; `message` is the sidecar's English text.
export interface BackendNotice {
    cause?: unknown;
    error_code?: unknown;
    source?: unknown;
    message?: string;
}

const COOLDOWN = 2000; // 2 seconds

const addMessageLog = (message_object: MessageLogRow) => {
    updateStore_MessageLogs((current) => keepRecentLogs([...current.data, message_object]));
};

// A send that failed, or every typed send still waiting when the core stopped (useReceiveRoutes.ts):
// the routes hand on what the core sent with a refusal, and only its id is read.
export const failSentMessageLog = (payload?: unknown) => {
    const id = typeof payload === "object" && payload !== null && "id" in payload ? payload.id : undefined;
    // Legacy terminal errors have no request ID. In that case all pending
    // typed sends are uncertain; realtime rows have their own outcomes.
    updateStore_MessageLogs(current => current.data.map(item => item.category === "sent" && item.status === "pending"
        && !item.realtime
        && (id === undefined || item.id === id) ? { ...item, status: "failed" } : item));
};

// A microphone line that waits for the user to send it (#1622): it goes into the message box after
// what the box holds, a space between, so that nothing typed there is lost. It is sent from there as
// typed text. The box keeps its focus as it is: the user may be in VRChat.
export const withHeldLine = (box: string, line: string): string => {
    const text = line.trim();
    if (!text) return box;
    const kept = box.trimEnd();
    return kept ? `${kept} ${text}` : text;
};
const holdInMessageBox = (line: unknown) => {
    if (typeof line === "string") updateStore_MessageInputValue(current => withHeldLine(current.data, line));
};

const addSystemMessageLog = (message: string | undefined) => {
    const uuid = crypto.randomUUID();
    const date = generateTimeData();

    addMessageLog({
        id: uuid,
        category: "system",
        status: "system",
        created_at: date,
        messages: {
            original: { message: message, transliteration: [] },
            translations: [],
        },
    });
};

// The messages and notices the core sends for the log, registered for the log (domainReceivers.ts,
// #1326). The words come from i18next, the instance the hooks' t reads.
const t = (key: string, values?: Record<string, unknown>) => i18next.t(key, values);
const messages = {
    // A recognition failure names its code; the core's `message` is English. errorText.ts
    // (logNoticeWords) chooses the words: the engine's reason for failing (`cause`: a refused key, a
    // rate limit, a timeout, a server error) before the general text, for the microphone or the
    // speaker when there are words for it.
    addSystemMessageLog_FromBackend: (payload: BackendNotice | null | undefined) => {
        const words = logNoticeWords([payload?.cause, payload?.error_code], payload?.source, payload?.message);
        addSystemMessageLog(words(t, key => i18next.exists(key)));
    },

    updateSentMessageLogById: (payload: BackendMessage | null | undefined) => {
        // Once shutting down, the backend answers a send with null: no row to update.
        if (payload?.id === undefined) return;
        updateStore_MessageLogs(updateItemById(payload.id, payload));
    },

    // The recorder's line that waits in the message box (#1622), or that the chatbox skipped because
    // a newer message went out first (#1999), is a row not sent, which says so.
    addSentMessageLog: (payload: NewBackendMessage) => {
        const held = payload.delivery_reason === "held";
        const message_object = generateMessageObject(payload, "sent", sentStatus(payload));
        addMessageLog(message_object);
        if (held) holdInMessageBox(payload.original.message);
    },

    addReceivedMessageLog: (payload: NewBackendMessage) => {
        const message_object = generateMessageObject(payload, "received");
        addMessageLog(message_object);
    },

    updateRealtimeCaption: (payload: RealtimeCaptionPayload | null | undefined) => {
        const atoms = getDefaultStore();
        let active = atoms.get(realtimeStateAtom);
        const owner = payload ? active[payload.source] : undefined;
        // The first caption can beat the first ready-state poll. It may bind
        // only the already accepted backend generation, never revive a stop.
        if (payload && payload.state !== "outcome" && owner?.requested && owner.generation === payload.generation && !owner.namespace) {
            active = { ...active, [payload.source]: { ...owner, namespace: payload.namespace } };
            atoms.set(realtimeStateAtom, active);
        }
        const logs = atoms.get(Atom_MessageLogs);
        const before = { rows: logs.data, retired: atoms.get(realtimeRetiredAtom) };
        const after = applyRealtimeCaption(before, payload, active);
        if (after !== before) {
            atoms.set(Atom_MessageLogs, { ...logs, state: "ok", data: keepRecentLogs(after.rows) });
            atoms.set(realtimeRetiredAtom, after.retired);
            // A microphone final left for the user to send (#1622) waits in the message box.
            holdInMessageBox(heldCaptionText(after, payload));
        }
    },
};
registerReceivers(getDefaultStore(), "message", {
    "/run/realtime_caption": messages.updateRealtimeCaption,
    "/run/send_message_box": messages.updateSentMessageLogById,
    "/run/transcription_send_mic_message": messages.addSentMessageLog,
    "/run/transcription_receive_speaker_message": messages.addReceivedMessageLog,
    "/run/transcription_ocr_message": messages.addReceivedMessageLog,
    "/run/word_filter": messages.addSystemMessageLog_FromBackend,
    "/run/transcription_recognition_error": messages.addSystemMessageLog_FromBackend,
});

export const useMessage = () => {
    const { currentMessageLogs } = useStore_MessageLogs();
    const { currentMessageInputValue, updateMessageInputValue } = useStore_MessageInputValue();

    // Whether the message was sent. A saved phrase with audio names its slot (#1746): the core plays
    // the audio in place of reading the words aloud.
    const sendMessage = async (message: unknown, uuid: string = crypto.randomUUID(), savedPhrase: string | null = null): Promise<boolean> => {
        // Reset before validation/transport so empty and failed sends also stop typing.
        stopTyping();
        if (typeof message !== "string" || !message.trim()) return false;
        const send_message_object = {
            id: uuid,
            message: message,
            ...(savedPhrase === null ? {} : { saved_phrase: savedPhrase }),
        };
        addMessageLog({
            id: uuid,
            category: "sent",
            status: "pending",
            created_at: generateTimeData(),
            messages: {
                original: { message: message, transliteration: [] },
                translations: [],
            },
        });
        // Add before sending: even an immediate response must find its row.
        try {
            const sent = await sendCommand("/run/send_message_box", send_message_object);
            if (sent === false) failSentMessageLog({ id: uuid });
            return sent;
        } catch {
            failSentMessageLog({ id: uuid });
            return false;
        }
    };

    const startTyping = () => {
        const now = Date.now();
        if (now - uiRefs.last_executed_time_startTyping >= COOLDOWN) {
            uiRefs.last_executed_time_startTyping = now;
            void sendCommand("/run/typing_message_box");
        }
    };

    const stopTyping = async () => {
        // A best-effort indicator reset must not prevent sending or settling a row.
        try {
            await sendCommand("/run/stop_typing_message_box");
        } catch { /* Ignore both synchronous errors and rejected promises. */ }
    };

    return {
        currentMessageLogs,
        sendMessage,
        addSystemMessageLog,
        ...messages,
        failSentMessageLog,

        currentMessageInputValue,
        updateMessageInputValue,

        startTyping,
        stopTyping,
    };
};

const generateTimeData = () => {
    return new Date().toLocaleTimeString(
        "ja-JP",
        { hour12: false, hour: "2-digit", minute: "2-digit" }
    );
};

// Why a message of the user's own stayed out of the chatbox although nothing failed
// ("vrchat_off": sending to VRChat is switched off; "held": put in the message box (#1622);
// "superseded": a newer message went out first (#1999)). Absent on every other row.
const deliveryReason = (data: { delivery_reason?: unknown } | null | undefined) =>
    typeof data?.delivery_reason === "string" ? { delivery_reason: data.delivery_reason } : {};

// The state of a row of the user's own that the core settled: not sent when the message did not
// leave for the chatbox, held for the user or skipped because a newer message went out first, as a
// realtime row skipped that way is. A message kept back by "vrchat_off" stays "ok": the row says so
// in its own words.
const sentStatus = (data: { delivery_reason?: unknown }) =>
    data.delivery_reason === "held" || data.delivery_reason === "superseded" ? "not_sent" : "ok";

const generateMessageObject = (data: NewBackendMessage, category: "sent" | "received", status = "ok"): MessageLogRow => {
    return {
        id: data.id ?? crypto.randomUUID(),
        created_at: generateTimeData(),
        category: category,
        status: status,
        source: data.source,
        ...deliveryReason(data),
        messages: {
            original: data.original,
            translations: data.translations ?? [],
        },
    };
};

const updateItemById = (id: string, updated_data: BackendMessage) => (current_items: AtomState<MessageLogRow[]>): MessageLogRow[] => {
    return current_items.data.map(item => {
        if (item.id === id) {
            if (updated_data.messages) {
                return { ...item, ...updated_data, created_at: item.created_at };
            }
            return {
                ...item,
                status: sentStatus(updated_data),
                ...deliveryReason(updated_data),
                messages: {
                    ...item.messages,
                    original: updated_data.original ?? item.messages?.original,
                    translations: updated_data.translations ?? item.messages?.translations,
                },
            };
        }
        return item;
    });
};
