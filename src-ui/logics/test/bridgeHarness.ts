import assert from "node:assert/strict";
import * as sharedWindow from "../configs/ocrSharedWindow.ts";
import * as avatarCueShapes from "../avatarOverlay/cues.ts";
import { atom } from "jotai/vanilla";
import type { Atom, PrimitiveAtom, WritableAtom } from "jotai/vanilla";
import type { ReactNode } from "react";
import type { AtomState, NotificationOptions } from "../store.ts";
import type { i18n as I18n } from "i18next";
import { hooks, loadModule } from "./hookHarness.ts";
import type { HookRuntime } from "./hookHarness.ts";
import * as recovery from "../common/pendingRequestRecovery.ts";
import * as initialization from "../common/initializationFields.ts";
import * as exitExpectation from "../common/sidecarExitExpectation.ts";
import { createInFlightRequests } from "../common/inFlightRequests.ts";
import type { ErrorPolicy, LateNotice } from "../common/inFlightRequests.ts";
import * as meterValue from "../common/meterValue.ts";
import * as utils from "../utils.ts";
import * as virtualMicShapes from "../voice/virtualMic.ts";
import * as voiceAuditionShapes from "../voice/voiceAudition.ts";
import * as savedPhraseRecordingShapes from "../savedPhrases/savedPhraseRecording.ts";
import * as stopVoiceShapes from "../voice/stopVoice.ts";
import * as gpuCheckShapes from "../support/gpuCheck.ts";
import * as talkAiShapes from "../talk_ai/talkAi.ts";
import * as talkViewShapes from "../talk_ai/talkView.ts";
import * as talkAiActionSlots from "../talk_ai/talkAiActions.ts";
import * as talkAiProxyShapes from "../talk_ai/talkAiProxy.ts";
import * as translatorLabel from "../main/translatorLabel.ts";
import * as translationCatalogShapes from "../translation/translationCatalog.ts";
import * as routeStateModule from "../voice/routeState.ts";
import * as pendingVoiceRequestModule from "../voice/pendingVoiceRequest.ts";
import * as realtimeCaptionStateModule from "../transcription/realtimeCaptionState.ts";
import * as transcriptionCatalogShapes from "../transcription/transcriptionCatalog.ts";
import { allReceivers, receiverName } from "../state/domainReceivers.ts";
import type { RouteEntry } from "./routeRecorder.ts";
import * as endpointPrivacy from "../common/endpointPrivacy.ts";
import * as speakerNames from "../common/speakerNames.ts";
import * as ioFlow from "../flow/ioFlow.ts";
import * as gpuMemory from "../flow/gpuMemory.ts";
import * as resourceUsageShapes from "../resources/resourceUsage.ts";
import * as resourceForecastShapes from "../resources/resourceForecast.ts";
import * as messageLogLimit from "../common/messageLogLimit.ts";
import * as switchBlocksModule from "../main/switchBlocks.ts";
import { TOGGLED_SWITCHES } from "../catalog/index.ts";

const messageFormat = { message: { prefix: "", suffix: "" }, separator: "\n",
    translation: { prefix: "", separator: "\n", suffix: "" }, translation_first: false };

export const deferred = <T = unknown>() => {
    // The executor runs at once, so both are set before deferred returns.
    let resolve: (value: T) => void = () => {}, reject: (reason?: unknown) => void = () => {};
    const promise = new Promise<T>((yes, no) => { resolve = yes; reject = no; });
    return { promise, resolve, reject };
};
export const flush = async () => { for (let i = 0; i < 20; i++) await Promise.resolve(); };

// imports: modules of the store to use in place of the stand-ins below.
export const loadBridgeStore = async (runtime: HookRuntime = hooks(), imports: Record<string, unknown> = {}) => {
    const subscriptions: Atom<unknown>[] = [];
    const jotai = { atom, getDefaultStore: () => runtime.store,
        useAtomValue: <T>(target: Atom<T>) => { subscriptions.push(target); return runtime.store.get(target); },
        useSetAtom: <T>(target: WritableAtom<T, [T], void>) => (value: T) => runtime.store.set(target, value),
    };
    const stores = await loadModule<typeof import("../store.ts")>(new URL("../store.ts", import.meta.url), runtime, {
        jotai,
        "@ui_configs": {},
        "./common/vrPanelTooltip": { keepNewestVrLayout: (_: unknown, next: unknown) => next },
        
        "./common/pendingRequestRecovery.ts": recovery,
        "./common/meterValue.ts": meterValue,
        "./common/initializationFields.ts": initialization,
        ...imports,
    });
    return { runtime, stores, jotai, subscriptions };
};

const noop = () => {};
type Stub = Record<string | symbol, unknown>;
// A module of hooks: what it is given, and for any other name a hook (use...) that returns another
// such module, or a function that does nothing.
const stubApi = (values: Record<string, unknown> = {}): Stub => new Proxy<Stub>({ __esModule: true, ...values }, {
    get: (target, key) => key in target ? target[key] : typeof key === "string" && key.startsWith("use") ? () => stubApi() : noop,
});

type BridgeStore = Awaited<ReturnType<typeof loadBridgeStore>>;
interface BridgeOverrides {
    configs?: Record<string, unknown>;
    main?: Record<string, unknown>;
    // Modules the error handling imports, in place of the stand-ins below (the cloud speech
    // recognition engines and the UI's limits are empty there).
    errors?: Record<string, unknown>;
}
// A notice the routes showed: its text (a translation key, or an element such as TranslatedNotice)
// and its options, as useNotificationStatus takes them.
export interface Notice {
    type: "error" | "warning" | "success";
    key: ReactNode;
    options: NotificationOptions | undefined;
}

// A notice's text when it is a text, as most are; the test fails there when the notice is missing or
// its text is an element. Reading a missing notice's key stopped with a TypeError before.
export function noticeText(notice: Notice | undefined): string {
    assert.ok(notice, "no notice");
    assert.equal(typeof notice.key, "string", "the notice's text is not a text");
    return typeof notice.key === "string" ? notice.key : "";
}

// A setting's atom in the store's registry of atoms (dynamicStoreAtoms), under its Atom_ name.
// The settings list makes each one a primitive atom of the setting's state, which the setting's hook
// writes; the registry keeps them as atoms of unknown values. This overload is the one place that
// says so.
export function settingAtom<T = unknown>(registry: Readonly<Record<string, Atom<unknown>>>, name: string): PrimitiveAtom<AtomState<T>>;
export function settingAtom(registry: Readonly<Record<string, Atom<unknown>>>, name: string): unknown {
    const target = registry[name];
    if (typeof target !== "object" || target === null) throw new TypeError(`the registry has no ${name}`);
    return target;
}

// The settings list (ui_config_setter.ts) on a bridge store, with its hooks' logic: the settings
// the routes are made from, and the category hooks that take their answers.
export const loadBridgeSettings = async ({ runtime, stores, jotai }: BridgeStore, common: Record<string, unknown> = stubApi()) => {
    const settingsLogics = await loadModule<typeof import("../configs/config_page_setter/useSettingsLogics.ts")>(new URL("../configs/config_page_setter/useSettingsLogics.ts", import.meta.url), runtime, {
        "@store": stores, "@utils": utils, "@logics_common": common,
    });
    return await loadModule<typeof import("../configs/config_page_setter/ui_config_setter.ts")>(new URL("../configs/config_page_setter/ui_config_setter.ts", import.meta.url), runtime, {
        jotai, "@store": stores, "../../common/pendingRequestRecovery.ts": recovery,
        "../../../../tests/contracts/vr_layout.json": {},
        "@ui_configs": { ui_configs: { send_message_format_parts: messageFormat, received_message_format_parts: messageFormat },
            ctranslate2_weight_type_status: [] },
        "./useSettingsLogics": settingsLogics,
    });
};

export const loadBridgeRoutes = async (
    loadCommon: (subject: BridgeStore) => Promise<Record<string, unknown>> = async () => ({}),
    i18n: I18n | null = null, overrides: BridgeOverrides = {},
) => {
    const subject = await loadBridgeStore();
    const { runtime, stores } = subject;
    const notices: Notice[] = [], reads: string[] = [];
    const useI18n = () => i18n ? { t: i18n.t.bind(i18n), i18n } : { t: (key: string) => key, i18n: { exists: () => false } };
    const notification = {
        showNotification_Error: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "error", key, options }),
        showNotification_Warning: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "warning", key, options }),
        showNotification_Success: noop, showNotification_SaveSuccess: noop, dismissNotification: noop,
    };
    const common = stubApi({
        useNotificationStatus: () => notification,
        useIsBackendReady: stores.useStore_IsBackendReady,
        useIsSoftwareUpdating: stores.useStore_IsSoftwareUpdating,
        ...await loadCommon(subject),
    });
    const send = async (endpoint: string) => { reads.push(endpoint); return true; };
    // The read a control held pending asks again (pendingRequestRecovery.ts), kept with the reads and
    // sent under a request_id of its own (bridge-read-1 and so on), which its answer repeats.
    let readsAgain = 0;
    const sendRead = (endpoint: string) => { reads.push(endpoint); return { requestId: `bridge-read-${++readsAgain}`, sent: Promise.resolve(true) }; };
    // The requests that wait for their answer (requestCommand, ipcClient.ts), which the routes settle
    // first. The domains' requests wait here under a request_id each, and are recorded with the reads
    // (and their data in `requested`); a test answers the oldest one of an endpoint with `answer`.
    const requests = createInFlightRequests();
    const waiting: { endpoint: string; requestId: string }[] = [], requested: [string, unknown][] = [];
    let requestCount = 0;
    const request = async (endpoint: string, data?: unknown, options: { errorPolicy?: ErrorPolicy; timeoutMs?: number; late?: LateNotice } = {}) => {
        reads.push(endpoint);
        requested.push([endpoint, data]);
        const requestId = `bridge-${++requestCount}`;
        waiting.push({ endpoint, requestId });
        // The page's shorter wait (RequestOptions.late) is the request's clock here too.
        const { reply } = requests.begin(requestId, endpoint, options.timeoutMs, options.errorPolicy, { late: options.late });
        // A request that ended without its answer (its wait ran out, or the session stopped) waits
        // no more: a later answer of its endpoint goes to the next one.
        void reply.then(() => {
            const index = waiting.findIndex(request => request.requestId === requestId);
            if (index >= 0) waiting.splice(index, 1);
        });
        return reply;
    };
    const domainIpc = { sendCommand: send, requestCommand: request };
    // What the modules outside React say and the words they say it in: the notices the test reads
    // with the others.
    const outsideNotices = { notices: {
        error: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "error", key, options }),
        warning: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "warning", key, options }),
        success: (key: ReactNode, options?: NotificationOptions) => notices.push({ type: "success", key, options }),
    } };
    const translator = { t: (key: string, options?: Record<string, unknown>) => i18n ? i18n.t(key, options) : key,
        exists: (key: string) => i18n ? i18n.exists(key) : false };
    // A refused stop, mute or resume, said where the user is (#1328).
    const voiceActionNotice = await loadModule<typeof import("../voice/voiceActionNotice.ts")>(new URL("../voice/voiceActionNotice.ts", import.meta.url), runtime, {
        i18next: translator, "@store": stores, "../common/useNotificationStatus.ts": outsideNotices,
    });
    const settings = await loadBridgeSettings(subject, common);
    const configs = stubApi({ ...Object.fromEntries([...new Set(settings.SETTINGS_ARRAY.map(setting => setting.Category))]
        .map(category => [`use${category}`, settings.createCategoryHook(category)])),
        ocrStartErrorKey: (code: string) => sharedWindow.startErrorKey(code, runtime.store.get(stores.Atom_OcrSharedWindow).data),
        ...overrides.configs });
    const languages = await loadModule<typeof import("../main/useLanguageSettings.ts")>(new URL("../main/useLanguageSettings.ts", import.meta.url), runtime, {
        "@store": stores, "@ui_configs": { translator_status: [] },
        "./languageMutations": { canChangeLanguageSettings: () => true, createLanguageRequestId: () => "test" },
    });
    // The main switches the core turns (useMainFunction's switches, #1580): stand-ins whose presses
    // do nothing, as the other hooks' functions here.
    const switches = Object.fromEntries(TOGGLED_SWITCHES.map(feature => [feature.id, stubApi()]));
    const main = stubApi({ ...languages, useMainFunction: () => stubApi({ switches }), ...overrides.main });
    const transcriptionConsent = await loadModule<typeof import("../transcription/useTranscriptionConsent.ts")>(new URL("../transcription/useTranscriptionConsent.ts", import.meta.url), runtime);
    const translationSetup = await loadModule<typeof import("../translation/useTranslationSetup.ts")>(new URL("../translation/useTranslationSetup.ts", import.meta.url), runtime);
    const ocrSetup = await loadModule<typeof import("../ocr/useOcrSetup.ts")>(new URL("../ocr/useOcrSetup.ts", import.meta.url), runtime);
    const recognitionFixes = await loadModule<typeof import("../transcription/recognitionFix.ts")>(new URL("../transcription/recognitionFix.ts", import.meta.url), runtime,
        { "../setup/firstRunSetup.ts": await import("../setup/firstRunSetup.ts") });
    // The fix's wait reads the answer of the download it started with the pure functions above (#517).
    const recognitionFix = await loadModule<typeof import("../transcription/useRecognitionFix.ts")>(new URL("../transcription/useRecognitionFix.ts", import.meta.url), runtime,
        { "./recognitionFix": recognitionFixes });
    const errors = await loadModule<typeof import("../_useBackendErrorHandling.ts")>(new URL("../_useBackendErrorHandling.ts", import.meta.url), runtime, {
        "@logics_common": common, "@logics_main": main, "@logics_configs": configs,
        "@useI18n": { useI18n },
        "./common/ipcClient.ts": { sendCommand: send },
        "./ui_configs": { ui_configs: {} }, "./configs/cloudTranscription": { CLOUD_TRANSCRIPTION_ENGINES: [] },
        "./main/translatorLabel": translatorLabel,
        "./transcription/useTranscriptionConsent": transcriptionConsent,
        "./translation/useTranslationSetup": translationSetup,
        "./ocr/useOcrSetup": ocrSetup,
        "./transcription/useRecognitionFix": recognitionFix,
        "./transcription/recognitionFix": recognitionFixes,
        ...overrides.errors,
    });
    // The real hooks below get their own hook slots, on the same store, so a test can read them
    // without disturbing the routes' render. Their domains register their receivers, lifecycles and
    // polls on that store (state/), where the routes find them.
    const localRuntime = hooks();
    localRuntime.store = runtime.store;
    // The model downloads, the two catalogs and the runtime setups (#1326): the real hooks.
    const downloads = await loadModule<typeof import("../voice/useModelDownloads.ts")>(new URL("../voice/useModelDownloads.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc,
    });
    const translationCatalogState = await loadModule<typeof import("../translation/translationCatalogState.ts")>(
        new URL("../translation/translationCatalogState.ts", import.meta.url), localRuntime, { "./translationCatalog.ts": translationCatalogShapes });
    const translationCatalog = await loadModule<typeof import("../translation/useTranslationCatalog.ts")>(new URL("../translation/useTranslationCatalog.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc, "./translationCatalogState.ts": translationCatalogState,
    });
    const transcriptionCatalog = await loadModule<typeof import("../transcription/useTranscriptionCatalog.ts")>(new URL("../transcription/useTranscriptionCatalog.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc, "./transcriptionCatalog.ts": transcriptionCatalogShapes,
    });
    const runtimes = await loadModule<typeof import("../voice/useVcRuntimes.ts")>(new URL("../voice/useVcRuntimes.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc,
    });
    // The voice, the speech servers and realtime recognition (#1326): the real hooks, after the
    // downloads and the catalogs, as their reads went out after theirs. The speech servers read the
    // voice's status.
    const voice = await loadModule<typeof import("../voice/useVoice.ts")>(new URL("../voice/useVoice.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc, "./routeState": routeStateModule, "./pendingVoiceRequest.ts": pendingVoiceRequestModule,
        "./voiceActionNotice.ts": voiceActionNotice,
    });
    const speech = await loadModule<typeof import("../voice/useSpeechServers.ts")>(new URL("../voice/useSpeechServers.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc, "./useVoice.ts": voice,
    });
    const realtime = await loadModule<typeof import("../transcription/useRealtimeASR.ts")>(new URL("../transcription/useRealtimeASR.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc, "@store": stores, "./realtimeCaptionState": realtimeCaptionStateModule,
    });
    const virtualMic = await loadModule<typeof import("../voice/useVirtualMic.ts")>(new URL("../voice/useVirtualMic.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc,
        "./virtualMic.ts": virtualMicShapes,
    });
    const firstRunSetup = await loadModule<typeof import("../setup/useFirstRunSetup.ts")>(new URL("../setup/useFirstRunSetup.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": { sendCommand: send },
    });
    // The voice audition (#415): the real hook, which sends what the cards press.
    const sent: [string, unknown][] = [];
    const voiceAudition = await loadModule<typeof import("../voice/useVoiceAudition.ts")>(new URL("../voice/useVoiceAudition.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": { sendCommand: send, requestCommand: async (endpoint: string, data?: unknown, options?: { errorPolicy?: ErrorPolicy; timeoutMs?: number; late?: LateNotice }) => {
            sent.push([endpoint, data]);
            return request(endpoint, data, options);
        } },
        "./voiceAudition.ts": voiceAuditionShapes,
    });
    // The top bar's stop (#937): the real hook, which sends the press and takes its answer.
    const stopVoice = await loadModule<typeof import("../voice/useStopVoice.ts")>(new URL("../voice/useStopVoice.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc, "./useVoice.ts": voice, "./voiceActionNotice.ts": voiceActionNotice,
        "./stopVoice.ts": stopVoiceShapes,
    });
    // The GPU check (#288): the real hook.
    const gpuCheck = await loadModule<typeof import("../support/useGpuCheck.ts")>(new URL("../support/useGpuCheck.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc,
        "./gpuCheck.ts": gpuCheckShapes,
    });
    // Talk AI (#388): the real hook, which keeps the conversation the routes answer.
    const talkAi = await loadModule<typeof import("../talk_ai/useTalkAiSession.ts")>(new URL("../talk_ai/useTalkAiSession.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc,
        "./talkAi.ts": talkAiShapes, "./talkView.ts": talkViewShapes, "./talkAiActions.ts": talkAiActionSlots,
    });
    // The proxy conversation (#1564): the real hook, which writes the session's status the start answers with.
    const talkAiProxy = await loadModule<typeof import("../talk_ai/useTalkAiProxy.ts")>(new URL("../talk_ai/useTalkAiProxy.ts", import.meta.url), localRuntime, {
        "../common/ipcClient.ts": domainIpc,
        "./useTalkAiSession.ts": talkAi, "./talkView.ts": talkViewShapes, "./talkAiProxy.ts": talkAiProxyShapes, "./talkAiActions.ts": talkAiActionSlots,
    });
    // The parts of every window that take the core's answers on their own (#1326): the real
    // modules.
    const answering: Record<string, unknown> = {};
    for (const [module, dependencies] of [
        ["./common/useInitProgress", {}], ["./common/useIsVrctAvailable", {}], ["./common/useComputeMode", {}],
        ["./common/useSoftwareVersion", {}],
        ["./common/useOpenFolder", { i18next: translator, "./useNotificationStatus.ts": outsideNotices }],
        ["./common/useHandleNetworkConnection", { i18next: translator, "./useNotificationStatus.ts": outsideNotices, "./endpointPrivacy": endpointPrivacy }],
        ["./common/useHandleOscQuery", { "./useNotificationStatus.ts": outsideNotices, "./TranslatedNotice": { TranslatedNotice: "translated-notice" } }],
        ["./common/useLLMConnection", {}], ["./common/useVrPanelPointer", { "@tauri-apps/api/event": { emit: noop } }],
        ["./common/useSpeakerNames", { "./speakerNames.ts": speakerNames, "./ipcClient.ts": domainIpc, i18next: translator,
            "./useNotificationStatus.ts": outsideNotices }],
        ["./flow/useIoFlow", { "./ioFlow.ts": ioFlow }], ["./flow/useGpuMemory", { "./gpuMemory.ts": gpuMemory }],
        // What the app uses of the PC now (#1924).
        ["./resources/useResourceUsage", { "./resourceUsage.ts": resourceUsageShapes }],
        ["./resources/useResourceForecast", { "./resourceForecast.ts": resourceForecastShapes }],
        ["./common/useMessage", { i18next: translator, "../transcription/useRealtimeASR": realtime,
            "../transcription/realtimeCaptionState": realtimeCaptionStateModule, "./messageLogLimit": messageLogLimit }],
        ["./common/useVolume", {}],
        // A saved phrase recorded into its audio (#1746).
        ["./savedPhrases/useSavedPhraseRecording", { "../common/ipcClient.ts": domainIpc, "./savedPhraseRecording.ts": savedPhraseRecordingShapes }],
        ["./avatarParameters/useAvatarParameterControl", { "./avatarParameters.ts": { avatarControlActions: {} } }],
        // The cues of the AI's avatar on the screen (#977).
        ["./avatarOverlay/useTalkAiAvatar", { "./cues.ts": avatarCueShapes }],
        ["./main/useMainFunction", {}], ["./main/useIsMainPageCompactMode", {}], ["./main/useMessageInputBoxRatio", { "@utils": utils }],
        // Why each main switch cannot be turned on yet, as the core answers it (#1333).
        ["./main/useSwitchBlocks", { "./switchBlocks.ts": switchBlocksModule, "../translation/useTranslationSetup": {}, "../ocr/useOcrSetup": {},
            "../setup/useFirstRunSetup": {} }],
    ] as const) {
        answering[module] = await loadModule(new URL(`.${module}.ts`, import.meta.url), localRuntime, { "@store": stores, ...dependencies });
    }
    // The language settings, loaded above for the error handling, take their answers too.
    answering["./main/useLanguageSettings"] = languages;
    // The hotkeys, which take the answers of their keys (#1326).
    const hotkeys = await loadModule<typeof import("../configs/config_page_setter/hotkeys/useHotkeys.ts")>(
        new URL("../configs/config_page_setter/hotkeys/useHotkeys.ts", import.meta.url), localRuntime, {
        "@store": stores, "@logics_common": common, "@logics_main": main, "@tauri-apps/plugin-global-shortcut": {},
        "@tauri-apps/api/core": {}, "@tauri-apps/api/event": {}, "../../../voice/useVoiceControls.ts": {}, "../../../talk_ai/talkAiActions.ts": {}, "../../../main/switchBlocks.ts": {},
        "../../useExperimentalFeature.ts": {},
    });
    const routes = await loadModule<typeof import("../useReceiveRoutes.ts")>(new URL("../useReceiveRoutes.ts", import.meta.url), runtime, {
        "@useI18n": { useI18n },
        "@store": stores, "@logics_common": common,
        "./transcription/useRealtimeASR": realtime, "./voice/useVirtualMic": virtualMic, "./voice/useVoice": voice,
        "./setup/useFirstRunSetup": firstRunSetup, "./voice/useVoiceAudition": voiceAudition, "./support/useGpuCheck": gpuCheck,
        "./voice/useStopVoice": stopVoice, "./talk_ai/useTalkAiSession": talkAi, "./talk_ai/useTalkAiProxy": talkAiProxy,
        "./voice/useSpeechServers": speech, "./voice/useModelDownloads": downloads, "./voice/useVcRuntimes": runtimes,
        "./translation/useTranslationCatalog": translationCatalog, "./transcription/useTranscriptionCatalog": transcriptionCatalog,
        ...answering,
        "./_useBackendErrorHandling": errors,
        "./configs/config_page_setter/ui_config_setter": settings,
        "./configs/config_page_setter/hotkeys/useHotkeys": hotkeys,
        "./common/pendingRequestRecovery.ts": recovery,
        "./common/initializationFields.ts": initialization,
        "./common/sidecarExitExpectation.ts": exitExpectation,
        "./common/ipcClient.ts": { receiveReply: requests.receive, sendCommand: send, sendRead, stopRequests: requests.stop },
        "./main/languageMutations": { receiveLanguageMutation: noop, resetLanguageMutations: noop, isLanguageMutation: () => false },
    });
    // The route table the routes run with: the table's own routes, and the receivers the settings and
    // the domains registered, named as the IPC reference names them.
    const routeTable: RouteEntry[] = [...routes.ANSWER_ONLY_ENDPOINTS.map(endpoint => ({ endpoint, hook_name: null, method_name: null })),
        ...[...allReceivers(runtime.store)].map(([endpoint, { owner, handler }]) => {
            const [hook_name, method_name] = receiverName(owner, handler).split(".");
            return { endpoint, hook_name, method_name };
        })];
    const handling = runtime.render(routes.useReceiveRoutes);
    // The core's answer to the oldest request of the endpoint still waiting, named by its request_id
    // as the core names it; a line that answers none when none waits.
    const answer = (endpoint: string, status: number, result?: unknown) => {
        const index = waiting.findIndex(request => request.endpoint === endpoint);
        const request_id = index < 0 ? undefined : waiting.splice(index, 1)[0].requestId;
        handling.receiveRoutes(request_id === undefined ? { endpoint, status, result } : { endpoint, status, result, request_id });
    };
    return { ...subject, notices, reads, requests, requested, answer, routeTable, virtualMic: () => localRuntime.render(virtualMic.useVirtualMic),
        voice: () => localRuntime.render(voice.useVoice), speechServers: () => localRuntime.render(speech.useSpeechServers),
        realtimeASR: () => localRuntime.render(realtime.useRealtimeASR), realtimeStateAtom: realtime.realtimeStateAtom,
        modelDownloads: () => localRuntime.render(downloads.useModelDownloads),
        translationCatalog: () => localRuntime.render(translationCatalog.useTranslationCatalog),
        transcriptionCatalog: () => localRuntime.render(transcriptionCatalog.useTranscriptionCatalog),
        vcRuntimes: () => localRuntime.render(runtimes.useVcRuntimes),
        firstRunSetup: () => localRuntime.render(firstRunSetup.useFirstRunSetup),
        voiceAudition: () => localRuntime.render(voiceAudition.useVoiceAudition), auditionSent: sent,
        stopVoice: () => localRuntime.render(stopVoice.useStopVoice),
        gpuCheck: () => localRuntime.render(gpuCheck.useGpuCheck),
        talkAi: () => localRuntime.render(talkAi.useTalkAiSession),
        ocrSetup: () => runtime.render(ocrSetup.useOcrSetup), translationSetup: () => runtime.render(translationSetup.useTranslationSetup),
        recognitionFix: () => runtime.render(recognitionFix.useRecognitionFix),
        ...handling };
};
