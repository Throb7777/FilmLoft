import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type FocusEvent as ReactFocusEvent, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent, type WheelEvent as ReactWheelEvent } from "react";
import { createPortal } from "react-dom";

type MediaKind = "movie" | "series" | "anime" | "unknown";
type Screen = "home" | "library" | "management" | "managementEdit" | "settings" | "detail";
type WatchState = "unwatched" | "watching" | "watched";
type UiLanguage = "zh-CN" | "en-US";
type WindowMode = "fullscreen" | "windowed" | "borderless";
type ExitBehavior = "ask" | "tray" | "exit";
type PowerAction = "exit" | "shutdown" | "sleep";
type HomeSelectOptions = { center?: boolean; userInitiated?: boolean };
type MediaFile = {
  path: string;
  relativePath: string;
  fileName: string;
  title: string;
  groupTitle: string;
  extension: string;
  sizeBytes: number;
  durationMs: number | null;
  modifiedMs: number | null;
  quickFingerprint: string;
  kindGuess: Exclude<MediaKind, "unknown">;
  year: number | null;
  season: number | null;
  episode: number | null;
  episodeSortKey: number | null;
  episodeLabel: string | null;
  posterPath: string | null;
  backdropPath: string | null;
};

type PlayerCandidate = { id: string; label: string; path: string; exists: boolean };
type PlayerChoice = PlayerCandidate & { downloadUrl: string; statusLabel: string };
type MediaSource = { id: number; path: string; name: string; createdAtMs: number; updatedAtMs: number };
type MediaItem = {
  id: number;
  mediaType: MediaKind;
  identityKey: string | null;
  title: string;
  originalTitle: string | null;
  year: number | null;
  overview: string | null;
  rating: number | null;
  countries: string | null;
  genres: string | null;
  durationMs: number | null;
  fileCount: number;
  episodeCount: number;
  createdAtMs: number;
  updatedAtMs: number;
  posterPath: string | null;
  backdropPath: string | null;
  isFavorite: boolean;
  userRating: number | null;
  lastPlayedAtMs: number | null;
  watchState: WatchState;
};

type MetadataCandidate = {
  id: number | null;
  mediaItemId: number;
  provider: string;
  externalId: string;
  mediaType: string;
  title: string;
  originalTitle: string | null;
  year: number | null;
  overview: string | null;
  rating: number | null;
  countries: string | null;
  genres: string | null;
  durationMs: number | null;
  posterUrl: string | null;
  backdropUrl: string | null;
  cachedPosterPath: string | null;
  cachedBackdropPath: string | null;
  extraBackdropUrls?: string[];
  confidence: number;
  status: string;
  failureReason: string | null;
};

type MetadataRuntimeConfig = {
  defaultTmdbAvailable: boolean;
  defaultTmdbSource: string;
  metadataProxyAvailable: boolean;
  metadataProxySource: string;
  bangumiUserAgent: string;
  tmdbAttribution: string;
};
type CacheInfo = {
  appDataDir: string;
  databasePath: string;
  databaseBytes: number;
  artworkCacheDir: string;
  artworkBytes: number;
  artworkFiles: number;
};
type LibraryMaintenanceReport = {
  scannedSources: number;
  skippedSources: number;
  failedSources: number;
  filesFound: number;
  changed: boolean;
  lastError: string | null;
};
type MetadataQueueReport = {
  queuedItems: number;
  pendingItems: number;
  runningItems: number;
  completedItems: number;
  failedItems: number;
};
type MetadataJobRunReport = {
  ran: boolean;
  mediaItemId: number | null;
  updatedItem: MediaItem | null;
  candidateItems: number;
  appliedItems: number;
  failedItems: number;
  changed: boolean;
  pendingItems: number;
  lastError: string | null;
};
type MetadataWorkerStatus = {
  running: boolean;
  cancelRequested: boolean;
  totalItems: number;
  completedItems: number;
  deferredItems: number;
  failedItems: number;
  appliedItems: number;
  candidateItems: number;
  changedItems: number;
  pendingItems: number;
  lastError: string | null;
};
type LibraryBuildPhase = "idle" | "scanning" | "local" | "queue" | "metadata" | "complete" | "paused" | "stopping" | "failed";
type LibraryBuildStepStatus = "pending" | "running" | "done" | "skipped" | "failed" | "stopped";
type LibraryBuildStep = {
  id: "scan" | "local" | "queue" | "metadata";
  label: string;
  status: LibraryBuildStepStatus;
  detail: string;
  completed: number;
  total: number;
};
type LibraryBuildState = {
  active: boolean;
  minimized: boolean;
  phase: LibraryBuildPhase;
  title: string;
  detail: string;
  total: number;
  completed: number;
  canEnter: boolean;
  canStop: boolean;
  canResume: boolean;
  error: string | null;
  steps: LibraryBuildStep[];
};

type ArtworkAsset = {
  id: number;
  mediaItemId: number;
  kind: string;
  source: string;
  path: string;
  selected: boolean;
  createdAtMs: number;
  role: "wide" | "poster" | string;
  displayName: string;
};

type FileWatchState = { mediaFilePath: string; lastPlayedAtMs: number | null; watchState: WatchState };
type PersonalSections = { continueWatching: MediaItem[]; recentlyPlayed: MediaItem[]; favorites: MediaItem[]; highRated: MediaItem[] };
type FolderEntry = { sourceId: number; sourceName: string; folderPath: string; relativeFolder: string; fileCount: number };
type ManagementItem = { item: MediaItem; candidateCount: number; acceptedCount: number; ignoredCount: number; bestCandidate: MetadataCandidate | null; sampleFilePath: string | null };
type ManualEditDraft = { id: number; mediaType: MediaKind; title: string; originalTitle: string; year: string; overview: string; rating: string; countries: string; genres: string; posterPath: string; backdropPath: string };
type LibraryFilter = { id: string; label: string; mediaType?: MediaKind; genre?: string; country?: string; year?: number; onlyFavorites?: boolean; highRated?: boolean };
type HomeFilterId = "all" | "continue" | "movie" | "series" | "anime" | "favorites" | "highRated" | "unknown";
type PlayableFileEntry = { file: MediaFile; label: string; title: string; detail: string; state: WatchState; accessibleLabel: string };
type PlayableFileGroup = { id: string; title: string; subtitle: string; entries: PlayableFileEntry[]; kind: "single" | "versions" | "episodes"; showHeader: boolean };
type LibraryStatusMetrics = { fileCount: number; continueCount: number; favoriteCount: number; watchedCount: number };

const PLAYER_PATH_KEY = "local-cinema.playerPath";
const PLAYER_ARGS_KEY = "local-cinema.playerArgs";
const METADATA_TMDB_KEY = "local-cinema.tmdbApiKey";
const METADATA_BANGUMI_KEY = "local-cinema.bangumiToken";
const METADATA_LANGUAGE_KEY = "local-cinema.metadataLanguage";
const UI_LANGUAGE_KEY = "local-cinema.uiLanguage";
const UI_SOUND_ENABLED_KEY = "local-cinema.uiSoundEnabled";
const UI_SOUND_VOLUME_KEY = "local-cinema.uiSoundVolume";
const WINDOW_MODE_KEY = "local-cinema.windowMode";
const EXIT_BEHAVIOR_KEY = "local-cinema.exitBehavior";
const DETAIL_BACKGROUND_KEY_PREFIX = "local-cinema.detailBackground.";
const FIRST_LAUNCH_INTRO_KEY = "local-cinema.firstLaunchIntroSeen";
const LAUNCH_INTRO_MS = {
  normal: 2100,
  first: 3600,
} as const;
const IDLE_METADATA_DELAY_MS = 30000;
const IDLE_METADATA_INTERVAL_MS = 45000;
const INITIAL_METADATA_BATCH_LIMIT = 200;
const HOME_DOCK_RENDER_RADIUS = 14;
const HOME_DOCK_ITEM_PITCH = 270;
const HOME_DOCK_DOUBLE_OPEN_GRACE_MS = 100;
const HOME_DOCK_REPEAT_OPEN_WINDOW_MS = 700;
const HOME_DOCK_SMOOTH_CENTER_SETTLE_MS = 420;
const FOCUSABLE_SELECTOR = [
  "button:not(:disabled)",
  "summary",
  "a[href]",
  "input:not(:disabled)",
  "select:not(:disabled)",
  "textarea:not(:disabled)",
  '[tabindex]:not([tabindex="-1"])',
].join(",");

const PLAYER_CATALOG = [
  { id: "potplayer", label: "\u0050\u006f\u0074\u0050\u006c\u0061\u0079\u0065\u0072", downloadUrl: "https://potplayer.daum.net/" },
  { id: "vlc", label: "\u0056\u004c\u0043", downloadUrl: "https://www.videolan.org/vlc/" },
  { id: "mpv", label: "\u006d\u0070\u0076", downloadUrl: "https://mpv.io/installation/" },
];

const BASE_LIBRARY_FILTERS: LibraryFilter[] = [
  { id: "all", label: "\u5168\u90e8" },
  { id: "movie", label: "\u7535\u5f71", mediaType: "movie" },
  { id: "series", label: "\u7535\u89c6\u5267", mediaType: "series" },
  { id: "anime", label: "\u52a8\u6f2b", mediaType: "anime" },
  { id: "unknown", label: "\u5f85\u786e\u8ba4", mediaType: "unknown" },
  { id: "favorites", label: "\u6536\u85cf", onlyFavorites: true },
  { id: "highRated", label: "\u9ad8\u8bc4\u5206", highRated: true },
];

const HOME_FILTER_IDS: HomeFilterId[] = ["all", "continue", "movie", "series", "anime", "favorites", "highRated", "unknown"];

type UiSoundVariant = "hover" | "focus" | "move" | "confirm" | "back" | "deny" | "mediaSelect" | "playStart" | "favoriteOn" | "favoriteOff" | "navMove";

type UiSoundTone = { frequency: number; endFrequency?: number; type?: OscillatorType; gain?: number; delay?: number };
type UiSoundProfile = { duration: number; attack: number; release: number; gain: number; lowpass: number; tones: UiSoundTone[]; air?: number };

const UI_SOUND_PROFILES: Record<UiSoundVariant, UiSoundProfile> = {
  hover: { duration: 0.038, attack: 0.014, release: 0.024, gain: 0.018, lowpass: 1300, tones: [{ frequency: 520, endFrequency: 540, type: "sine" }] },
  focus: { duration: 0.046, attack: 0.014, release: 0.034, gain: 0.026, lowpass: 1500, tones: [{ frequency: 440, endFrequency: 466, type: "sine" }] },
  move: { duration: 0.068, attack: 0.016, release: 0.052, gain: 0.038, lowpass: 1700, tones: [{ frequency: 247, endFrequency: 294, type: "sine" }, { frequency: 370, endFrequency: 392, type: "sine", gain: 0.14, delay: 0.018 }] },
  navMove: { duration: 0.072, attack: 0.016, release: 0.054, gain: 0.04, lowpass: 1750, tones: [{ frequency: 294, endFrequency: 330, type: "sine" }, { frequency: 440, endFrequency: 466, type: "sine", gain: 0.14, delay: 0.02 }] },
  mediaSelect: { duration: 0.092, attack: 0.018, release: 0.07, gain: 0.046, lowpass: 1850, tones: [{ frequency: 220, endFrequency: 247, type: "sine" }, { frequency: 330, endFrequency: 370, type: "sine", gain: 0.18, delay: 0.024 }] },
  playStart: { duration: 0.3, attack: 0.028, release: 0.22, gain: 0.074, lowpass: 2100, air: 0.026, tones: [{ frequency: 147, endFrequency: 196, type: "sine" }, { frequency: 294, endFrequency: 392, type: "sine", gain: 0.18, delay: 0.06 }, { frequency: 587, endFrequency: 659, type: "sine", gain: 0.08, delay: 0.12 }] },
  favoriteOn: { duration: 0.24, attack: 0.024, release: 0.17, gain: 0.06, lowpass: 2200, air: 0.018, tones: [{ frequency: 294, endFrequency: 330, type: "sine" }, { frequency: 370, endFrequency: 440, type: "sine", gain: 0.2, delay: 0.05 }] },
  favoriteOff: { duration: 0.15, attack: 0.018, release: 0.11, gain: 0.036, lowpass: 1700, tones: [{ frequency: 330, endFrequency: 247, type: "sine" }, { frequency: 440, endFrequency: 330, type: "sine", gain: 0.12, delay: 0.026 }] },
  confirm: { duration: 0.118, attack: 0.018, release: 0.084, gain: 0.048, lowpass: 1900, air: 0.012, tones: [{ frequency: 294, endFrequency: 330, type: "sine" }, { frequency: 440, endFrequency: 494, type: "sine", gain: 0.16, delay: 0.035 }] },
  back: { duration: 0.13, attack: 0.016, release: 0.1, gain: 0.04, lowpass: 1550, tones: [{ frequency: 330, endFrequency: 220, type: "sine" }, { frequency: 440, endFrequency: 294, type: "sine", gain: 0.12, delay: 0.022 }] },
  deny: { duration: 0.16, attack: 0.016, release: 0.12, gain: 0.042, lowpass: 1350, tones: [{ frequency: 196, endFrequency: 165, type: "sine" }, { frequency: 247, endFrequency: 196, type: "sine", gain: 0.18, delay: 0.03 }] },
};

function isEditableElement(element: Element | null) {
  return element instanceof HTMLInputElement || element instanceof HTMLTextAreaElement || element instanceof HTMLSelectElement || (element instanceof HTMLElement && element.isContentEditable);
}

function visibleFocusableElements(root: ParentNode = document) {
  return Array.from(root.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((element) => {
    if (element.hasAttribute("disabled") || element.getAttribute("aria-hidden") === "true") return false;
    const style = window.getComputedStyle(element);
    if (style.visibility === "hidden" || style.display === "none") return false;
    const rect = element.getBoundingClientRect();
    return rect.width > 4 && rect.height > 4 && rect.bottom > 0 && rect.right > 0 && rect.top < window.innerHeight && rect.left < window.innerWidth;
  });
}

function focusWithoutPageScroll(element: HTMLElement | undefined | null) {
  element?.focus({ preventScroll: true });
}

function waitForAnimationFrames(count: number) {
  return new Promise<void>((resolve) => {
    const next = (remaining: number) => {
      if (remaining <= 0) {
        resolve();
        return;
      }
      window.requestAnimationFrame(() => next(remaining - 1));
    };
    next(count);
  });
}

async function waitForLaunchPaint() {
  await waitForAnimationFrames(2);
  await new Promise((resolve) => window.setTimeout(resolve, 220));
  await waitForAnimationFrames(2);
}

function moveFocusByArrow(direction: "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight", fromElement: HTMLElement | null) {
  const focusables = visibleFocusableElements();
  if (!focusables.length) return false;
  if (!fromElement || !focusables.includes(fromElement)) {
    focusWithoutPageScroll(focusables[0]);
    return true;
  }
  const fromRect = fromElement.getBoundingClientRect();
  const fromX = fromRect.left + fromRect.width / 2;
  const fromY = fromRect.top + fromRect.height / 2;
  const vertical = direction === "ArrowUp" || direction === "ArrowDown";
  const positive = direction === "ArrowDown" || direction === "ArrowRight";
  let best: { element: HTMLElement; score: number } | null = null;
  for (const element of focusables) {
    if (element === fromElement) continue;
    const rect = element.getBoundingClientRect();
    const x = rect.left + rect.width / 2;
    const y = rect.top + rect.height / 2;
    const primary = vertical ? y - fromY : x - fromX;
    if (positive ? primary <= 6 : primary >= -6) continue;
    const cross = vertical ? Math.abs(x - fromX) : Math.abs(y - fromY);
    const score = Math.abs(primary) * 2 + cross;
    if (!best || score < best.score) best = { element, score };
  }
  if (!best) {
    const currentIndex = focusables.indexOf(fromElement);
    const nextIndex = positive ? Math.min(focusables.length - 1, currentIndex + 1) : Math.max(0, currentIndex - 1);
    best = { element: focusables[nextIndex] ?? focusables[0], score: 0 };
  }
  focusWithoutPageScroll(best.element);
  return true;
}

function useUiSound(enabled: boolean, volume: number) {
  const audioContextRef = useRef<AudioContext | null>(null);
  const lastPlayedAtRef = useRef<Record<UiSoundVariant, number>>({
    hover: 0, focus: 0, move: 0, confirm: 0, back: 0, deny: 0, mediaSelect: 0, playStart: 0, favoriteOn: 0, favoriteOff: 0, navMove: 0,
  });

  return useCallback((variant: UiSoundVariant = "focus") => {
    if (!enabled || volume <= 0) return;
    const now = performance.now();
    const elapsed = now - lastPlayedAtRef.current[variant];
    if ((variant === "hover" || variant === "focus" || variant === "move" || variant === "navMove") && elapsed < 170) return;
    lastPlayedAtRef.current[variant] = now;

    const AudioContextCtor = window.AudioContext || (window as Window & { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
    if (!AudioContextCtor) return;
    const context = audioContextRef.current ?? new AudioContextCtor();
    audioContextRef.current = context;

    const play = async () => {
      if (context.state === "suspended") await context.resume();
      const profile = UI_SOUND_PROFILES[variant];
      const startedAt = context.currentTime + 0.004;
      const masterVolume = Math.min(2.5, Math.max(0, volume * 4));
      const filter = context.createBiquadFilter();
      const output = context.createGain();
      filter.type = "lowpass";
      filter.frequency.setValueAtTime(profile.lowpass, startedAt);
      filter.Q.setValueAtTime(0.32, startedAt);
      output.gain.setValueAtTime(0.0001, startedAt);
      output.gain.exponentialRampToValueAtTime(Math.max(0.0001, profile.gain * masterVolume), startedAt + profile.attack);
      output.gain.exponentialRampToValueAtTime(0.0001, startedAt + profile.duration);
      filter.connect(output);
      output.connect(context.destination);
      if (profile.air) {
        const delay = context.createDelay(0.08);
        const airGain = context.createGain();
        delay.delayTime.setValueAtTime(0.032, startedAt);
        airGain.gain.setValueAtTime(profile.air * masterVolume, startedAt);
        airGain.gain.exponentialRampToValueAtTime(0.0001, startedAt + profile.duration + 0.05);
        filter.connect(delay);
        delay.connect(airGain);
        airGain.connect(context.destination);
      }

      for (const tone of profile.tones) {
        const oscillator = context.createOscillator();
        const toneGain = context.createGain();
        const toneStart = startedAt + (tone.delay ?? 0);
        const toneEnd = startedAt + profile.duration;
        oscillator.type = tone.type ?? "sine";
        oscillator.frequency.setValueAtTime(tone.frequency, toneStart);
        oscillator.frequency.exponentialRampToValueAtTime(Math.max(1, tone.endFrequency ?? tone.frequency), Math.max(toneStart + 0.006, toneEnd - profile.release * 0.2));
        toneGain.gain.setValueAtTime(Math.max(0.0001, tone.gain ?? 1), toneStart);
        oscillator.connect(toneGain);
        toneGain.connect(filter);
        oscillator.start(toneStart);
        oscillator.stop(toneEnd + 0.018);
      }
    };
    void play();
  }, [enabled, volume]);
}

function App() {
  const [screen, setScreen] = useState<Screen>("home");
  const [previousScreen, setPreviousScreen] = useState<Screen>("home");
  const [mediaFiles, setMediaFiles] = useState<MediaFile[]>([]);
  const [mediaSources, setMediaSources] = useState<MediaSource[]>([]);
  const [mediaItems, setMediaItems] = useState<MediaItem[]>([]);
  const [personalSections, setPersonalSections] = useState<PersonalSections>({ continueWatching: [], recentlyPlayed: [], favorites: [], highRated: [] });
  const [libraryItems, setLibraryItems] = useState<MediaItem[]>([]);
  const [folderEntries, setFolderEntries] = useState<FolderEntry[]>([]);
  const [selectedFolder, setSelectedFolder] = useState<FolderEntry | null>(null);
  const [folderFiles, setFolderFiles] = useState<MediaFile[]>([]);
  const [managementItems, setManagementItems] = useState<ManagementItem[]>([]);
  const [managementStatus, setManagementStatus] = useState("\u51c6\u5907\u7ba1\u7406\u5a92\u4f53\u5e93\u3002");
  const [managementFilter, setManagementFilter] = useState("pending");
  const [managementQuery, setManagementQuery] = useState("");
  const [selectedManagementIds, setSelectedManagementIds] = useState<Set<number>>(() => new Set());
  const [editingItem, setEditingItem] = useState<MediaItem | null>(null);
  const [mergeTargetId, setMergeTargetId] = useState("");
  const [isManaging, setIsManaging] = useState(false);
  const [libraryFilter, setLibraryFilter] = useState<LibraryFilter>(BASE_LIBRARY_FILTERS[0]);
  const [libraryQuery, setLibraryQuery] = useState("");
  const [librarySort, setLibrarySort] = useState("recent");
  const [selectedItemIndex, setSelectedItemIndex] = useState(0);
  const [homeFilterId, setHomeFilterId] = useState<HomeFilterId>("all");
  const [homeHeroItemId, setHomeHeroItemId] = useState<number | null>(null);
  const [homePreviewItemId, setHomePreviewItemId] = useState<number | null>(null);
  const [detailItem, setDetailItem] = useState<MediaItem | null>(null);
  const [detailFiles, setDetailFiles] = useState<MediaFile[]>([]);
  const [fileWatchStates, setFileWatchStates] = useState<FileWatchState[]>([]);
  const [selectedFilePath, setSelectedFilePath] = useState("");
  const [playerPath, setPlayerPath] = useState(() => localStorage.getItem(PLAYER_PATH_KEY) ?? "");
  const [playerArgs, setPlayerArgs] = useState(() => localStorage.getItem(PLAYER_ARGS_KEY) ?? "");
  const [tmdbApiKey, setTmdbApiKey] = useState(() => localStorage.getItem(METADATA_TMDB_KEY) ?? "");
  const [bangumiToken, setBangumiToken] = useState(() => localStorage.getItem(METADATA_BANGUMI_KEY) ?? "");
  const [metadataLanguage, setMetadataLanguage] = useState(() => localStorage.getItem(METADATA_LANGUAGE_KEY) ?? "zh-CN");
  const [uiLanguage, setUiLanguage] = useState<UiLanguage>(() => localStorage.getItem(UI_LANGUAGE_KEY) === "en-US" ? "en-US" : "zh-CN");
  const [metadataRuntime, setMetadataRuntime] = useState<MetadataRuntimeConfig | null>(null);
  const [cacheInfo, setCacheInfo] = useState<CacheInfo | null>(null);
  const [cacheStatus, setCacheStatus] = useState("");
  const [metadataCandidates, setMetadataCandidates] = useState<MetadataCandidate[]>([]);
  const [backgroundAssets, setBackgroundAssets] = useState<ArtworkAsset[]>([]);
  const [selectedBackgroundPath, setSelectedBackgroundPath] = useState<string | null>(null);
  const [relatedSeasons, setRelatedSeasons] = useState<MediaItem[]>([]);
  const [homeBackdropPath, setHomeBackdropPath] = useState<string | null>(null);
  const [metadataStatus, setMetadataStatus] = useState("\u8fd8\u6ca1\u6709\u8054\u7f51\u8bc6\u522b\u5019\u9009\u3002");
  const [metadataSearchTargetId, setMetadataSearchTargetId] = useState<number | null>(null);
  const [players, setPlayers] = useState<PlayerCandidate[]>([]);
  const [isScanning, setIsScanning] = useState(false);
  const [initialScanReadyToEnter, setInitialScanReadyToEnter] = useState(false);
  const [status, setStatus] = useState("\u9009\u62e9\u4e00\u4e2a\u5f71\u89c6\u76ee\u5f55\u5f00\u59cb\u626b\u63cf\u3002");
  const [libraryStatus, setLibraryStatus] = useState("\u51c6\u5907\u6d4f\u89c8\u5a92\u4f53\u5e93\u3002");
  const [transientNotice, setTransientNotice] = useState("");
  const [uiSoundEnabled, setUiSoundEnabled] = useState(() => localStorage.getItem(UI_SOUND_ENABLED_KEY) !== "false");
  const [uiSoundVolume, setUiSoundVolume] = useState(() => {
    const storedRaw = localStorage.getItem(UI_SOUND_VOLUME_KEY);
    const stored = Number(storedRaw);
    if (storedRaw == null || !Number.isFinite(stored) || stored < 0) return 0.5;
    if (Math.abs(stored - 0.14) < 0.001 || Math.abs(stored - 0.35) < 0.001) return 0.5;
    return stored;
  });
  const [windowMode, setWindowMode] = useState<WindowMode>(() => parseWindowMode(localStorage.getItem(WINDOW_MODE_KEY)));
  const [exitBehavior, setExitBehavior] = useState<ExitBehavior>(() => parseExitBehavior(localStorage.getItem(EXIT_BEHAVIOR_KEY)));
  const [exitPromptVisible, setExitPromptVisible] = useState(false);
  const [rememberExitChoice, setRememberExitChoice] = useState(false);
  const [trayMode, setTrayMode] = useState(false);
  const [libraryBuild, setLibraryBuild] = useState<LibraryBuildState>({
    active: false,
    minimized: false,
    phase: "idle",
    title: "",
    detail: "",
    total: 0,
    completed: 0,
    canEnter: false,
    canStop: false,
    canResume: false,
    error: null,
    steps: buildLibraryBuildSteps(uiLanguage),
  });
  const [powerMenuSignal, setPowerMenuSignal] = useState(0);
  const [launchIntro, setLaunchIntro] = useState<"first" | "normal" | "done">(() => {
    const hasSeenIntro = localStorage.getItem(FIRST_LAUNCH_INTRO_KEY) === "true";
    const hasExistingPrefs = [PLAYER_PATH_KEY, METADATA_LANGUAGE_KEY, UI_LANGUAGE_KEY, WINDOW_MODE_KEY, EXIT_BEHAVIOR_KEY]
      .some((key) => localStorage.getItem(key) != null);
    return hasSeenIntro || hasExistingPrefs ? "normal" : "first";
  });
  const [homeShuffleSeed] = useState(() => createHomeShuffleSeed());
  const [launchWindowVisible, setLaunchWindowVisible] = useState(false);
  const homeRailScrollPositionsRef = useRef<Record<HomeFilterId, number>>(HOME_FILTER_IDS.reduce((acc, id) => ({ ...acc, [id]: 0 }), {} as Record<HomeFilterId, number>));
  const startupMaintenanceStartedRef = useRef(false);
  const autoMetadataRunningRef = useRef(false);
  const metadataIdleTimerRef = useRef(0);
  const transientNoticeTimerRef = useRef(0);
  const libraryBuildStopRequestedRef = useRef(false);
  const firstRunBuildActiveRef = useRef(false);
  const metadataInteractiveModeRef = useRef(false);
  const lastWorkerChangedItemsRef = useRef(0);
  const lastUserInteractionAtRef = useRef(Date.now());
  const screenRef = useRef<Screen>("home");
  const homeBackdropRequestRef = useRef(0);
  const pendingHomeSelectRef = useRef<{ item?: MediaItem; options?: HomeSelectOptions } | null>(null);
  const homeSelectFrameRef = useRef(0);
  const homeSelectedIndexRef = useRef(0);
  const homeInitialSelectionPendingRef = useRef(false);
  const homeAutoFollowFirstItemRef = useRef(false);
  const homeUserSelectedRef = useRef(false);
  const selectedItemIdRef = useRef<number | null>(null);
  const libraryReturnStateRef = useRef<{ itemId: number; scrollY: number; filterId: string; query: string; sort: string } | null>(null);
  const launchWindowShownRef = useRef(false);

  const selectedItem = mediaItems[selectedItemIndex];
  const homeItems = useMemo(() => buildHomeRailItems(mediaItems, personalSections, homeFilterId, homeShuffleSeed), [mediaItems, personalSections, homeFilterId, homeShuffleSeed]);
  const homeSelectedIndexRaw = selectedItem ? homeItems.findIndex((item) => item.id === selectedItem.id) : -1;
  const homeSelectedIndex = homeSelectedIndexRaw >= 0 ? homeSelectedIndexRaw : 0;
  const homeSelectedItem = homeItems[homeSelectedIndex] ?? homeItems[0] ?? selectedItem;
  const homeHeroItem = homeItems.find((item) => item.id === homeHeroItemId) ?? homeSelectedItem;
  const selectedDetailFile = detailFiles.find((file) => file.path === selectedFilePath) ?? detailFiles[0];
  const groupedItems = useMemo(() => groupMediaItems(mediaItems), [mediaItems]);
  const titleSuffixContext = useMemo(() => buildTitleSuffixContext(mediaItems), [mediaItems]);
  const statusMetrics = useMemo<LibraryStatusMetrics>(() => ({
    fileCount: mediaFiles.length,
    continueCount: personalSections.continueWatching.length || mediaItems.filter((item) => item.watchState === "watching").length,
    favoriteCount: personalSections.favorites.length || mediaItems.filter((item) => item.isFavorite).length,
    watchedCount: mediaItems.filter((item) => item.watchState === "watched").length,
  }), [mediaFiles.length, mediaItems, personalSections]);
  const facets = useMemo(() => buildFacets(mediaItems), [mediaItems]);
  const firstRun = mediaSources.length === 0 && mediaItems.length === 0 && !isScanning;
  const showOnboarding = firstRun || initialScanReadyToEnter || (isScanning && mediaSources.length === 0 && mediaItems.length === 0);
  const playUiSound = useUiSound(uiSoundEnabled, uiSoundVolume);
  const getHomeRailScrollPosition = useCallback((filterId: HomeFilterId) => homeRailScrollPositionsRef.current[filterId] ?? 0, []);
  const setHomeRailScrollPosition = useCallback((filterId: HomeFilterId, scrollLeft: number) => {
    homeRailScrollPositionsRef.current[filterId] = Math.max(0, scrollLeft);
  }, []);
  const transitionToScreen = useCallback((nextScreen: Screen) => {
    if (nextScreen === screen) return;
    setScreen(nextScreen);
  }, [screen]);

  useEffect(() => { screenRef.current = screen; }, [screen]);
  useEffect(() => {
    const mode = launchIntro;
    if (mode === "done" || !launchWindowVisible) return;
    const doneTimer = window.setTimeout(() => {
      if (mode === "first") localStorage.setItem(FIRST_LAUNCH_INTRO_KEY, "true");
      setLaunchIntro("done");
    }, LAUNCH_INTRO_MS[mode]);
    return () => window.clearTimeout(doneTimer);
  }, [launchIntro, launchWindowVisible]);
  useLayoutEffect(() => {
    if (screen !== "library") return;
    const restore = libraryReturnStateRef.current;
    if (!restore) return;
    libraryReturnStateRef.current = null;
    const sameLibraryView = restore.filterId === libraryFilter.id && restore.query === libraryQuery && restore.sort === librarySort;
    window.requestAnimationFrame(() => {
      if (sameLibraryView) {
        window.scrollTo({ top: restore.scrollY, left: 0, behavior: "auto" });
        return;
      }
      document
        .querySelector<HTMLElement>(`[data-library-item-id="${restore.itemId}"]`)
        ?.scrollIntoView({ block: "center", inline: "nearest" });
    });
  }, [screen, libraryItems.length, libraryFilter.id, libraryQuery, librarySort]);
  useEffect(() => { homeSelectedIndexRef.current = homeSelectedIndex; }, [homeSelectedIndex, homeFilterId, homeItems.length]);
  useEffect(() => { selectedItemIdRef.current = selectedItem?.id ?? null; }, [selectedItem?.id]);
  useEffect(() => {
    const shouldFollowFirst = homeInitialSelectionPendingRef.current || homeAutoFollowFirstItemRef.current;
    if (!shouldFollowFirst && homeHeroItemId != null) return;
    if (!homeItems.length || (shouldFollowFirst && (screen !== "home" || showOnboarding || homeUserSelectedRef.current))) return;
    const firstHomeItem = homeItems[0];
    if (!firstHomeItem) return;
    if (selectedItem?.id === firstHomeItem.id) {
      setHomeHeroItemId(firstHomeItem.id);
      homeInitialSelectionPendingRef.current = false;
      if (shouldFollowFirst) homeAutoFollowFirstItemRef.current = true;
      return;
    }
    const nextIndex = mediaItems.findIndex((item) => item.id === firstHomeItem.id);
    if (nextIndex < 0) return;
    homeSelectedIndexRef.current = 0;
    selectedItemIdRef.current = firstHomeItem.id;
    setHomeHeroItemId(firstHomeItem.id);
    setSelectedItemIndex(nextIndex);
    homeInitialSelectionPendingRef.current = false;
    if (shouldFollowFirst) homeAutoFollowFirstItemRef.current = true;
  }, [homeHeroItemId, homeItems, mediaItems, screen, selectedItem?.id, showOnboarding]);
  useEffect(() => {
    if (initialScanReadyToEnter && screen !== "home") setInitialScanReadyToEnter(false);
  }, [initialScanReadyToEnter, screen]);

  useEffect(() => {
    invoke<PlayerCandidate[]>("detect_players")
      .then((candidates) => {
        setPlayers(candidates);
        const firstExisting = candidates.find((candidate) => candidate.exists);
        if (!playerPath && firstExisting) {
          setPlayerPath(firstExisting.path);
          localStorage.setItem(PLAYER_PATH_KEY, firstExisting.path);
        }
      })
      .catch(() => setPlayers([]));
  }, []);

  useEffect(() => { void loadPersistedLibrary(); }, []);
  useEffect(() => {
    if (!mediaSources.length || startupMaintenanceStartedRef.current) return;
    if (trayMode) return;
    if (isScanning || libraryBuild.active || firstRunBuildActiveRef.current || initialScanReadyToEnter) return;
    if (metadataRuntime == null && !tmdbApiKey.trim() && !bangumiToken.trim()) return;
    startupMaintenanceStartedRef.current = true;
    const timer = window.setTimeout(() => {
      void runStartupMaintenance();
    }, 3500);
    return () => window.clearTimeout(timer);
  }, [mediaSources.length, metadataRuntime?.defaultTmdbAvailable, metadataRuntime?.metadataProxyAvailable, tmdbApiKey, bangumiToken, trayMode]);
  useEffect(() => { localStorage.setItem(UI_LANGUAGE_KEY, uiLanguage); }, [uiLanguage]);
  useEffect(() => {
    localStorage.setItem(UI_SOUND_ENABLED_KEY, String(uiSoundEnabled));
    localStorage.setItem(UI_SOUND_VOLUME_KEY, String(uiSoundVolume));
  }, [uiSoundEnabled, uiSoundVolume]);
  useEffect(() => {
    localStorage.setItem(WINDOW_MODE_KEY, windowMode);
    let cancelled = false;
    const applyAndShow = async () => {
      try {
        await invoke("apply_window_mode", { mode: windowMode });
      } catch (error) {
        if (launchWindowShownRef.current) {
          setStatus(`\u7a97\u53e3\u6a21\u5f0f\u5207\u6362\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
        }
      }
      if (cancelled || launchWindowShownRef.current) return;
      await waitForLaunchPaint();
      if (cancelled || launchWindowShownRef.current) return;
      await getCurrentWindow().show().catch(() => {});
      launchWindowShownRef.current = true;
      setLaunchWindowVisible(true);
    };
    void applyAndShow();
    return () => {
      cancelled = true;
    };
  }, [windowMode]);
  useEffect(() => {
    localStorage.setItem(EXIT_BEHAVIOR_KEY, exitBehavior);
    void invoke("set_exit_behavior", { behavior: exitBehavior }).catch(() => {});
  }, [exitBehavior]);
  useEffect(() => {
    let disposed = false;
    let unlistenClose: (() => void) | undefined;
    let unlistenTray: (() => void) | undefined;
    void listen("app-close-requested", () => {
      handleExitRequest();
    }).then((unlisten) => {
      if (disposed) unlisten();
      else unlistenClose = unlisten;
    }).catch(() => {});
    void listen<boolean>("app-tray-mode-changed", (event) => {
      setTrayMode(Boolean(event.payload));
    }).then((unlisten) => {
      if (disposed) unlisten();
      else unlistenTray = unlisten;
    }).catch(() => {});
    return () => {
      disposed = true;
      unlistenClose?.();
      unlistenTray?.();
    };
  }, [exitBehavior]);
  useEffect(() => { invoke<MetadataRuntimeConfig>("metadata_runtime_config").then(setMetadataRuntime).catch(() => setMetadataRuntime(null)); }, []);
  useEffect(() => {
    const markActive = () => { lastUserInteractionAtRef.current = Date.now(); };
    window.addEventListener("pointerdown", markActive, { passive: true });
    window.addEventListener("keydown", markActive);
    window.addEventListener("wheel", markActive, { passive: true });
    return () => {
      window.removeEventListener("pointerdown", markActive);
      window.removeEventListener("keydown", markActive);
      window.removeEventListener("wheel", markActive);
    };
  }, []);
  useEffect(() => () => {
    if (homeSelectFrameRef.current) window.cancelAnimationFrame(homeSelectFrameRef.current);
  }, []);
  useEffect(() => {
    if (!((import.meta as ImportMeta & { env?: { DEV?: boolean } }).env?.DEV)) return;
    const qaWindow = window as Window & {
      __LOCAL_CINEMA_QA_RELOAD_LIBRARY__?: () => Promise<void>;
      __LOCAL_CINEMA_QA_SELECTED_ITEM_ID__?: () => number | null;
      __LOCAL_CINEMA_QA_SCAN_DIRECTORIES__?: (roots: string[]) => Promise<void>;
    };
    qaWindow.__LOCAL_CINEMA_QA_RELOAD_LIBRARY__ = () => loadPersistedLibrary();
    qaWindow.__LOCAL_CINEMA_QA_SELECTED_ITEM_ID__ = () => selectedItemIdRef.current;
    qaWindow.__LOCAL_CINEMA_QA_SCAN_DIRECTORIES__ = (roots: string[]) => scanDirectories(roots);
    return () => {
      delete qaWindow.__LOCAL_CINEMA_QA_RELOAD_LIBRARY__;
      delete qaWindow.__LOCAL_CINEMA_QA_SELECTED_ITEM_ID__;
      delete qaWindow.__LOCAL_CINEMA_QA_SCAN_DIRECTORIES__;
    };
  });
  useEffect(() => {
    if (!mediaItems.length) return;
    if (!(metadataRuntime?.metadataProxyAvailable || metadataRuntime?.defaultTmdbAvailable || tmdbApiKey.trim() || bangumiToken.trim())) return;
    if (libraryBuild.active) return;
    const tick = () => {
      if (trayMode) return;
      if (Date.now() - lastUserInteractionAtRef.current < IDLE_METADATA_DELAY_MS) return;
      void runQueuedMetadataStep("idle", 20);
    };
    const initialTimer = window.setTimeout(tick, IDLE_METADATA_DELAY_MS);
    metadataIdleTimerRef.current = window.setInterval(tick, IDLE_METADATA_INTERVAL_MS);
    return () => {
      window.clearTimeout(initialTimer);
      if (metadataIdleTimerRef.current) window.clearInterval(metadataIdleTimerRef.current);
      metadataIdleTimerRef.current = 0;
    };
  }, [mediaItems.length, metadataRuntime?.defaultTmdbAvailable, metadataRuntime?.metadataProxyAvailable, tmdbApiKey, bangumiToken, metadataLanguage, libraryBuild.active, trayMode]);
  useEffect(() => {
    if (screen !== "settings") return;
    void refreshCacheInfo();
  }, [screen]);
  useEffect(() => {
    if (!libraryBuild.active || libraryBuild.phase !== "metadata") return;
    let cancelled = false;
    const updateFromStatus = async () => {
      try {
        const worker = await invoke<MetadataWorkerStatus>("metadata_worker_status");
        if (cancelled) return;
        const total = Math.max(worker.totalItems, worker.completedItems + worker.pendingItems + worker.deferredItems, 0);
        const completed = Math.min(total || worker.completedItems, worker.completedItems);
        const settled = !worker.running && worker.pendingItems === 0 && worker.deferredItems === 0;
        const complete = settled && worker.failedItems === 0;
        const hasIncomplete = settled && worker.failedItems > 0;
        setLibraryBuild((current) => ({
          ...current,
          phase: complete ? "complete" : "metadata",
          title: complete ? uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u5b8c\u6210", "Metadata completion finished") : hasIncomplete ? uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u6709\u672a\u5b8c\u6210\u9879", "Metadata completion has unfinished items") : current.title,
          detail: complete ? uiLabel(uiLanguage, "\u8d44\u6599\u5df2\u5199\u5165\u672c\u5730\u5e93\u3002", "Metadata has been written to the local library.") : hasIncomplete ? uiLabel(uiLanguage, "\u90e8\u5206\u6761\u76ee\u8fd8\u7f3a\u5c11\u5143\u6570\u636e\u6216\u56fe\u7247\uff0c\u53ef\u70b9\u51fb\u7ee7\u7eed\u91cd\u8bd5\u3002", "Some items are still missing metadata or artwork; continue can retry them.") : uiLabel(uiLanguage, "\u6b63\u5728\u4e0b\u8f7d\u5143\u6570\u636e\u3001\u6d77\u62a5\u548c\u6a2a\u56fe\u3002", "Downloading metadata, posters, and backdrops."),
          total,
          completed,
          canStop: !settled,
          canResume: hasIncomplete || (!worker.running && (worker.pendingItems > 0 || worker.deferredItems > 0)),
          canEnter: true,
          steps: updateLibraryBuildStep(current.steps, "metadata", {
            status: complete ? "done" : hasIncomplete ? "failed" : "running",
            completed,
            total,
            detail: complete
              ? uiLabel(uiLanguage, `\u5df2\u5b8c\u6210 ${completed}/${total}\u3002`, `Completed ${completed}/${total}.`)
              : hasIncomplete
                ? uiLabel(uiLanguage, `\u5df2\u5b8c\u6210 ${completed}/${total}\uff0c\u4ecd\u6709 ${worker.failedItems} \u4e2a\u672a\u5b8c\u6210\u3002`, `Completed ${completed}/${total}; ${worker.failedItems} unfinished.`)
              : uiLabel(uiLanguage, `\u5df2\u5904\u7406 ${completed}/${total}\uff0c\u5ef6\u540e\u91cd\u8bd5 ${worker.deferredItems} \u4e2a\uff0c\u5931\u8d25 ${worker.failedItems} \u4e2a\u3002`, `Processed ${completed}/${total}; ${worker.deferredItems} deferred, ${worker.failedItems} failed.`),
          }),
        }));
        if (worker.changedItems > lastWorkerChangedItemsRef.current) {
          lastWorkerChangedItemsRef.current = worker.changedItems;
          await loadPersistedLibrary(selectedItemIdRef.current ?? undefined);
        }
      } catch (error) {
        console.warn("Metadata worker status failed", error);
      }
    };
    void updateFromStatus();
    const timer = window.setInterval(() => { void updateFromStatus(); }, 2500);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [libraryBuild.active, libraryBuild.phase, uiLanguage]);
  useEffect(() => { if (screen === "library") void loadLibraryBrowse(); }, [screen, libraryFilter, libraryQuery, librarySort]);
  useEffect(() => { if (screen === "management") void loadManagement(); }, [screen, managementFilter, managementQuery]);
  useEffect(() => () => {
    if (transientNoticeTimerRef.current) window.clearTimeout(transientNoticeTimerRef.current);
  }, []);
  useEffect(() => {
    if (!homeSelectedItem) { setHomeHeroItemId(null); return; }
    const timer = window.setTimeout(() => setHomeHeroItemId(homeSelectedItem.id), 150);
    return () => window.clearTimeout(timer);
  }, [homeSelectedItem?.id]);
  useEffect(() => {
    const item = homeHeroItem;
    const requestId = ++homeBackdropRequestRef.current;
    if (!item) {
      setHomeBackdropPath(null);
      return;
    }
    setHomeBackdropPath(pickRandomBackgroundPath(item, [], []));
    void invoke<ArtworkAsset[]>("list_artwork_assets_for_item", { mediaItemId: item.id })
      .then((assets) => {
        if (requestId !== homeBackdropRequestRef.current) return;
        setHomeBackdropPath(pickRandomBackgroundPath(item, [], assets));
      })
      .catch(() => {
        if (requestId !== homeBackdropRequestRef.current) return;
        setHomeBackdropPath(pickRandomBackgroundPath(item, [], []));
      });
  }, [homeHeroItem?.id, homeHeroItem?.backdropPath, homeHeroItem?.posterPath]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (screen !== "home" || detailItem || !homeItems.length) return;
      const activeElement = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      if (isEditableElement(activeElement)) return;
      const activeControl = activeElement?.closest<HTMLElement>("button, summary, input, select, textarea, a");
      const focusSelectedDockCard = () => {
        window.setTimeout(() => {
          const card = document.querySelector<HTMLElement>(`.psDockTrack .psCoverCard[data-item-id="${homeSelectedIndexRef.current >= 0 ? homeItems[homeSelectedIndexRef.current]?.id : ""}"]`);
          focusWithoutPageScroll(card);
        }, 90);
      };
      if (event.key === "Home" || event.key === "End") {
        event.preventDefault();
        playUiSound("move");
        const nextIndex = event.key === "Home" ? 0 : homeItems.length - 1;
        homeSelectedIndexRef.current = nextIndex;
        scheduleHomeSelect(homeItems[nextIndex], { center: true, userInitiated: true });
        focusSelectedDockCard();
        return;
      }
      if (event.key === "ArrowRight" || event.key === "ArrowLeft") {
        if (activeControl && !activeControl.classList.contains("psCoverCard")) {
          event.preventDefault();
          if (moveFocusByArrow(event.key, activeControl)) playUiSound("focus");
          return;
        }
        event.preventDefault();
        playUiSound("move");
        const direction = event.key === "ArrowRight" ? 1 : -1;
        const currentIndex = Math.max(0, Math.min(homeSelectedIndexRef.current, homeItems.length - 1));
        const nextIndex = Math.max(0, Math.min(currentIndex + direction, homeItems.length - 1));
        homeSelectedIndexRef.current = nextIndex;
        scheduleHomeSelect(homeItems[nextIndex], { center: true, userInitiated: true });
        focusSelectedDockCard();
        return;
      }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (moveFocusByArrow(event.key, activeControl ?? activeElement)) playUiSound("focus");
        return;
      }
      if (event.key === "Enter" && activeControl) {
        event.preventDefault();
        playUiSound("confirm");
        if (activeControl.classList.contains("psCoverCard")) {
          const itemId = Number(activeControl.dataset.itemId);
          const item = homeItems.find((entry) => entry.id === itemId) ?? homeSelectedItem;
          if (item && item.id === homeSelectedItem?.id) {
            void openDetail(item);
            return;
          }
        }
        activeControl.click();
        return;
      }
      if (event.key === "Enter" && homeSelectedItem) {
        event.preventDefault();
        playUiSound("confirm");
        void openDetail(homeSelectedItem);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [screen, detailItem, homeItems, homeSelectedIndex, homeSelectedItem, playUiSound]);

  useEffect(() => {
    let lastHoverTarget: Element | null = null;
    let lastHoverAt = 0;
    const onPointerOver = (event: PointerEvent) => {
      if (event.pointerType === "touch") return;
      const target = event.target instanceof Element ? event.target.closest("button, select, input, textarea, summary") : null;
      const related = event.relatedTarget instanceof Element ? event.relatedTarget : null;
      if (!target || target.contains(related) || target.hasAttribute("disabled")) return;
      const now = performance.now();
      if (target === lastHoverTarget && now - lastHoverAt < 900) return;
      if (now - lastHoverAt < 170) return;
      lastHoverTarget = target;
      lastHoverAt = now;
      playUiSound("hover");
    };
    const onFocusIn = (event: FocusEvent) => {
      const target = event.target instanceof Element ? event.target.closest("button, select, input, textarea") : null;
      if (!target || target.hasAttribute("disabled")) return;
      playUiSound("focus");
    };
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target instanceof HTMLElement ? event.target.closest<HTMLElement>("button, select") : null;
      if (!target || target.hasAttribute("disabled")) return;
      const semanticSound = target.dataset.uiSound as UiSoundVariant | undefined;
      playUiSound(semanticSound ?? (target.classList.contains("closeButton") ? "back" : "confirm"));
    };
    document.addEventListener("pointerover", onPointerOver);
    document.addEventListener("focusin", onFocusIn);
    document.addEventListener("pointerdown", onPointerDown);
    return () => {
      document.removeEventListener("pointerover", onPointerOver);
      document.removeEventListener("focusin", onFocusIn);
      document.removeEventListener("pointerdown", onPointerDown);
    };
  }, [playUiSound]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.key !== "Escape") return;
      const activeElement = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      if (activeElement?.matches("input, select, textarea")) return;
      event.preventDefault();
      if (libraryBuild.active && !libraryBuild.minimized) {
        playUiSound("back");
        minimizeLibraryBuild();
        return;
      }
      if (screen === "detail") {
        playUiSound("back");
        closeDetail();
        return;
      }
      if (screen === "managementEdit") {
        playUiSound("back");
        transitionToScreen("management");
        return;
      }
      if (screen === "management") {
        playUiSound("back");
        transitionToScreen("settings");
        return;
      }
      if (screen === "library" || screen === "settings") {
        playUiSound("back");
        transitionToScreen("home");
        return;
      }
      if (screen === "home") {
        playUiSound("confirm");
        setPowerMenuSignal((value) => value + 1);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [screen, libraryBuild.active, libraryBuild.minimized, playUiSound, transitionToScreen]);

  function mergeUpdatedItems(updatedItems: MediaItem[], preferredItemId?: number) {
    if (!updatedItems.length) return;
    const updatedById = new Map(updatedItems.map((item) => [item.id, item]));
    setMediaItems((items) => {
      const existingIds = new Set(items.map((item) => item.id));
      const merged = items.map((item) => updatedById.get(item.id) ?? item);
      for (const item of updatedItems) {
        if (!existingIds.has(item.id)) merged.push(item);
      }
      const nextSelectedId = preferredItemId ?? selectedItemIdRef.current;
      if (nextSelectedId) {
        const nextIndex = merged.findIndex((item) => item.id === nextSelectedId);
        if (nextIndex >= 0) {
          selectedItemIdRef.current = merged[nextIndex].id;
          setSelectedItemIndex(nextIndex);
        }
      }
      return merged;
    });
    setLibraryItems((items) => items.map((item) => updatedById.get(item.id) ?? item));
    setManagementItems((items) => items.map((entry) => ({ ...entry, item: updatedById.get(entry.item.id) ?? entry.item })));
    setDetailItem((item) => item ? (updatedById.get(item.id) ?? item) : item);
  }

  async function loadPersistedLibrary(preferredItemId?: number) {
    const previousSelectedId = preferredItemId ?? selectedItemIdRef.current;
    try {
      const [sources, files, items, personal] = await Promise.all([
        invoke<MediaSource[]>("list_media_sources"),
        invoke<MediaFile[]>("list_media_files"),
        invoke<MediaItem[]>("list_media_items"),
        invoke<PersonalSections>("list_personal_sections"),
      ]);
      setMediaSources(sources);
      setMediaFiles(files);
      setMediaItems(items);
      setPersonalSections(personal);
      setDetailItem((item) => item ? (items.find((entry) => entry.id === item.id) ?? item) : item);
      if (previousSelectedId) {
        const nextIndex = items.findIndex((item) => item.id === previousSelectedId);
        if (nextIndex >= 0) {
          selectedItemIdRef.current = items[nextIndex].id;
          setSelectedItemIndex(nextIndex);
        } else {
          selectedItemIdRef.current = items[0]?.id ?? null;
          setSelectedItemIndex(0);
        }
      } else if (items.length) {
        selectedItemIdRef.current = items[0].id;
        setSelectedItemIndex(0);
      } else {
        selectedItemIdRef.current = null;
      }
      setStatus(items.length ? `\u5df2\u4ece\u672c\u5730\u6570\u636e\u5e93\u8f7d\u5165 ${items.length} \u4e2a\u5a92\u4f53\u6761\u76ee\u3002${files.length} \u4e2a\u89c6\u9891\u6587\u4ef6\u3002` : "\u9009\u62e9\u4e00\u4e2a\u5f71\u89c6\u76ee\u5f55\u5f00\u59cb\u626b\u63cf\u3002");
    } catch (error) {
      setStatus(`\u8f7d\u5165\u5a92\u4f53\u5e93\u5931\u8d25\uff1a${String(error)}`);
    }
  }

  async function runStartupMaintenance() {
    try {
      setLibraryBuild((current) => ({
        ...current,
        active: true,
        minimized: true,
        phase: "scanning",
        title: uiLabel(uiLanguage, "\u6b63\u5728\u68c0\u67e5\u65b0\u589e\u5a92\u4f53", "Checking for new media"),
        detail: uiLabel(uiLanguage, "\u542f\u52a8\u540e\u6b63\u5728\u5feb\u901f\u626b\u63cf\u5df2\u914d\u7f6e\u7684\u5a92\u4f53\u76ee\u5f55\u3002", "Quickly scanning configured media folders after startup."),
        completed: 0,
        total: mediaSources.length,
        canEnter: true,
        canStop: false,
        canResume: false,
        error: null,
        steps: updateLibraryBuildStep(buildLibraryBuildSteps(uiLanguage), "scan", {
          status: "running",
          completed: 0,
          total: mediaSources.length,
          detail: uiLabel(uiLanguage, "\u68c0\u67e5\u65b0\u589e\u548c\u7f3a\u5931\u7684\u89c6\u9891\u6587\u4ef6\u3002", "Checking for new and missing video files."),
        }),
      }));
      const report = await invoke<LibraryMaintenanceReport>("maintain_media_library", {
        maxSourceAgeMs: 6 * 60 * 60 * 1000,
        force: false,
      });
      if (report.changed) {
        await loadPersistedLibrary(selectedItemIdRef.current ?? undefined);
      }
      setLibraryBuild((current) => ({
        ...current,
        phase: "complete",
        title: report.changed ? uiLabel(uiLanguage, "\u5df2\u540c\u6b65\u65b0\u589e\u5a92\u4f53", "New media synced") : uiLabel(uiLanguage, "\u5a92\u4f53\u5e93\u5df2\u68c0\u67e5", "Library checked"),
        detail: report.scannedSources > 0
          ? uiLabel(uiLanguage, `\u626b\u63cf ${report.scannedSources} \u4e2a\u6765\u6e90\uff0c\u53d1\u73b0 ${report.filesFound} \u4e2a\u89c6\u9891\u6587\u4ef6\u3002`, `Scanned ${report.scannedSources} sources and found ${report.filesFound} video files.`)
          : uiLabel(uiLanguage, "\u5df2\u68c0\u67e5\u5a92\u4f53\u76ee\u5f55\uff0c\u6682\u65e0\u9700\u8981\u66f4\u65b0\u7684\u5185\u5bb9\u3002", "Media folders were checked; there is nothing new to update."),
        completed: Math.max(report.scannedSources, mediaSources.length),
        total: Math.max(report.scannedSources, mediaSources.length),
        canEnter: true,
        canStop: false,
        canResume: false,
        steps: updateLibraryBuildStep(updateLibraryBuildStep(current.steps, "scan", {
          status: report.failedSources > 0 ? "failed" : "done",
          completed: report.scannedSources,
          total: Math.max(report.scannedSources, mediaSources.length),
          detail: report.lastError ?? (report.scannedSources > 0
            ? uiLabel(uiLanguage, "\u542f\u52a8\u5feb\u901f\u68c0\u67e5\u5df2\u5b8c\u6210\u3002", "Startup quick check finished.")
            : uiLabel(uiLanguage, "\u672c\u5730\u5a92\u4f53\u76ee\u5f55\u8fd1\u671f\u5df2\u68c0\u67e5\uff0c\u5df2\u8df3\u8fc7\u91cd\u590d\u626b\u63cf\u3002", "Local media folders were checked recently, so the repeated scan was skipped.")),
        }), "local", {
          status: "done",
          completed: mediaItems.length,
          total: mediaItems.length,
          detail: uiLabel(uiLanguage, "\u672c\u5730\u5a92\u4f53\u5e93\u5df2\u5efa\u7acb\u3002", "The local media library is already built."),
        }),
      }));
      if (report.scannedSources > 0) {
        setStatus(uiLabel(uiLanguage, `后台同步完成：扫描 ${report.scannedSources} 个来源，发现 ${report.filesFound} 个视频文件。`, `Background sync finished: scanned ${report.scannedSources} sources and found ${report.filesFound} video files.`));
      }
      await resumeMetadataWorker("startup");
    } catch (error) {
      console.warn("Library maintenance failed", error);
      await resumeMetadataWorker("startup");
    }
  }

  async function runAutoMetadataSync(reason: "startup" | "scan" = "startup") {
    await runQueuedMetadataStep(reason === "scan" ? "scan" : "idle", reason === "scan" ? 60 : 20);
  }

  async function runQueuedMetadataStep(reason: "idle" | "scan" | "settings", enqueueLimit = 20) {
    if (autoMetadataRunningRef.current) return;
    const hasMetadataAccess = metadataRuntime?.metadataProxyAvailable || metadataRuntime?.defaultTmdbAvailable || Boolean(tmdbApiKey.trim()) || Boolean(bangumiToken.trim());
    if (!hasMetadataAccess) return;
    if (reason === "idle" && Date.now() - lastUserInteractionAtRef.current < IDLE_METADATA_DELAY_MS) return;
    autoMetadataRunningRef.current = true;
    try {
      lastWorkerChangedItemsRef.current = 0;
      const status = await invoke<MetadataWorkerStatus>("start_metadata_worker", {
        limit: enqueueLimit,
        priority: reason === "scan" ? 6 : 0,
        minConfidence: 0.88,
        tmdbApiKey: tmdbApiKey.trim() || null,
        bangumiToken: bangumiToken.trim() || null,
        language: metadataLanguage || "zh-CN",
      });
      if (reason !== "idle" && (status.running || status.pendingItems > 0)) {
        setStatus(uiLabel(uiLanguage, "后台资料补全已启动。", "Background metadata completion has started."));
      }
    } catch (error) {
      console.warn("Auto metadata sync failed", error);
    } finally {
      autoMetadataRunningRef.current = false;
    }
  }

  function applyWorkerStatusToBuild(worker: MetadataWorkerStatus, mode: "startup" | "running" | "paused" = "running") {
    const total = Math.max(worker.totalItems, worker.completedItems + worker.pendingItems + worker.deferredItems, 0);
    const completed = Math.min(total || worker.completedItems, worker.completedItems);
    const settled = !worker.running && worker.pendingItems === 0 && worker.deferredItems === 0;
    const complete = settled && worker.failedItems === 0;
    const hasIncomplete = settled && worker.failedItems > 0;
    const paused = mode === "paused" || worker.cancelRequested;
    setLibraryBuild((current) => ({
      ...current,
      active: true,
      minimized: firstRunBuildActiveRef.current && !metadataInteractiveModeRef.current ? false : true,
      phase: paused ? "paused" : complete ? "complete" : "metadata",
      title: paused ? uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u5df2\u6682\u505c", "Metadata completion paused") : complete ? uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u5b8c\u6210", "Metadata completion finished") : hasIncomplete ? uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u6709\u672a\u5b8c\u6210\u9879", "Metadata completion has unfinished items") : uiLabel(uiLanguage, "\u6b63\u5728\u8865\u5168\u5a92\u4f53\u8d44\u6599", "Completing media metadata"),
      detail: paused ? uiLabel(uiLanguage, "\u5269\u4f59\u4efb\u52a1\u4f1a\u4fdd\u7559\uff0c\u70b9\u51fb\u7ee7\u7eed\u540e\u4ece\u5f53\u524d\u961f\u5217\u6062\u590d\u3002", "Remaining tasks are kept; continue resumes the current queue.") : complete ? uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u5df2\u5b8c\u6210\u3002", "Metadata completion is finished.") : hasIncomplete ? uiLabel(uiLanguage, "\u90e8\u5206\u6761\u76ee\u8fd8\u7f3a\u5c11\u5143\u6570\u636e\u6216\u56fe\u7247\uff0c\u53ef\u70b9\u51fb\u7ee7\u7eed\u91cd\u8bd5\u3002", "Some items are still missing metadata or artwork; continue can retry them.") : uiLabel(uiLanguage, "\u6b63\u5728\u4e0b\u8f7d\u5143\u6570\u636e\u3001\u6d77\u62a5\u548c\u6a2a\u56fe\u3002", "Downloading metadata, posters, and backdrops."),
      total,
      completed,
      canEnter: true,
      canStop: !settled && !paused,
      canResume: paused || (!worker.running && (worker.pendingItems > 0 || worker.deferredItems > 0 || worker.failedItems > 0)),
      error: worker.lastError,
      steps: updateLibraryBuildStep(updateLibraryBuildStep(updateLibraryBuildStep(current.steps, "local", {
        status: "done",
        completed: mediaItems.length,
        total: mediaItems.length,
        detail: uiLabel(uiLanguage, "\u672c\u5730\u5a92\u4f53\u5e93\u5df2\u5efa\u7acb\u3002", "The local media library is already built."),
      }), "queue", {
        status: "done",
        completed: total,
        total,
        detail: uiLabel(uiLanguage, `${total} 个条目在后台队列中。`, `${total} items are in the background queue.`),
      }), "metadata", {
        status: paused ? "stopped" : complete ? "done" : hasIncomplete ? "failed" : "running",
        completed,
        total,
        detail: complete
          ? uiLabel(uiLanguage, `已完成 ${completed}/${total}。`, `Completed ${completed}/${total}.`)
          : hasIncomplete
            ? uiLabel(uiLanguage, `已完成 ${completed}/${total}，仍有 ${worker.failedItems} 个未完成。`, `Completed ${completed}/${total}; ${worker.failedItems} unfinished.`)
          : uiLabel(uiLanguage, `已处理 ${completed}/${total}，延后重试 ${worker.deferredItems} 个，失败 ${worker.failedItems} 个。`, `Processed ${completed}/${total}; ${worker.deferredItems} deferred, ${worker.failedItems} failed.`),
      }),
    }));
  }

  async function resumeMetadataWorker(reason: "startup" | "scan" | "settings" = "startup") {
    const hasMetadataAccess = metadataRuntime?.metadataProxyAvailable || metadataRuntime?.defaultTmdbAvailable || Boolean(tmdbApiKey.trim()) || Boolean(bangumiToken.trim());
    if (!hasMetadataAccess) return;
    lastWorkerChangedItemsRef.current = 0;
    const status = await invoke<MetadataWorkerStatus>("start_metadata_worker", {
      limit: reason === "scan" ? 120 : 80,
      priority: reason === "scan" ? 8 : 2,
      minConfidence: 0.88,
      tmdbApiKey: tmdbApiKey.trim() || null,
      bangumiToken: bangumiToken.trim() || null,
      language: metadataLanguage || "zh-CN",
    });
    applyWorkerStatusToBuild(status, "running");
  }

  async function runInitialMetadataBuild(totalHint: number): Promise<boolean> {
    const hasMetadataAccess = metadataRuntime?.metadataProxyAvailable || metadataRuntime?.defaultTmdbAvailable || Boolean(tmdbApiKey.trim()) || Boolean(bangumiToken.trim());
    if (!hasMetadataAccess) {
      const skippedDetail = uiLabel(uiLanguage, "没有可用的联网配置，已跳过联网补全。", "No metadata provider is available, so online completion was skipped.");
      setLibraryBuild((current) => ({
        ...current,
        steps: updateLibraryBuildStep(updateLibraryBuildStep(current.steps, "queue", {
          status: "skipped",
          detail: skippedDetail,
        }), "metadata", {
          status: "skipped",
          completed: 0,
          total: 0,
          detail: skippedDetail,
        }),
      }));
      return false;
    }
    setLibraryBuild((current) => ({
      ...current,
      phase: "queue",
      title: uiLabel(uiLanguage, "正在建立本地资料任务", "Preparing metadata tasks"),
      detail: uiLabel(uiLanguage, "正在筛选需要联网补全的媒体。", "Finding media that needs metadata."),
      completed: 0,
      total: totalHint,
      canEnter: true,
      canStop: true,
      canResume: false,
      steps: updateLibraryBuildStep(current.steps, "queue", {
        status: "running",
        completed: 0,
        total: totalHint,
        detail: uiLabel(uiLanguage, "正在筛选缺少片长、简介或封面的条目。", "Finding items that are missing runtime, synopsis, or poster."),
      }),
    }));
    lastWorkerChangedItemsRef.current = 0;
    const worker = await invoke<MetadataWorkerStatus>("start_metadata_worker", {
      limit: Math.max(1, Math.min(INITIAL_METADATA_BATCH_LIMIT, totalHint || INITIAL_METADATA_BATCH_LIMIT)),
      priority: 10,
      minConfidence: 0.88,
      tmdbApiKey: tmdbApiKey.trim() || null,
      bangumiToken: bangumiToken.trim() || null,
      language: metadataLanguage || "zh-CN",
    });
    const total = Math.max(0, worker.totalItems || worker.pendingItems || 0);
    const completed = Math.max(0, worker.completedItems);
    setLibraryBuild((current) => ({
      ...current,
      phase: "metadata",
      title: uiLabel(uiLanguage, "正在补全媒体资料", "Completing metadata"),
      detail: worker.running
        ? uiLabel(uiLanguage, "正在下载元数据、海报和横图。", "Downloading metadata, posters, and backdrops.")
        : uiLabel(uiLanguage, "没有需要联网补全的条目。", "No items need online metadata."),
      total,
      completed,
      canEnter: true,
      canStop: true,
      canResume: false,
      steps: updateLibraryBuildStep(updateLibraryBuildStep(current.steps, "queue", {
        status: "done",
        completed: total,
        total,
        detail: uiLabel(uiLanguage, `${total} 个条目需要补全。`, `${total} items need metadata.`),
      }), "metadata", {
        status: worker.running ? "running" : "skipped",
        completed,
        total,
        detail: worker.running ? uiLabel(uiLanguage, "正在下载元数据、海报和横图。", "Downloading metadata, posters, and backdrops.") : uiLabel(uiLanguage, "没有需要联网补全的条目。", "No items need online metadata."),
      }),
    }));
    return worker.running;
  }

  async function loadLibraryBrowse() {
    setLibraryStatus("姝ｅ湪璇诲彇鍒嗙被鍜屾悳绱㈢粨鏋?..");
    try {
      const items = await invoke<MediaItem[]>("list_media_items_filtered", {
        query: libraryQuery.trim() || null,
        mediaType: libraryFilter.mediaType ?? null,
        genre: libraryFilter.genre ?? null,
        country: libraryFilter.country ?? null,
        year: libraryFilter.year ?? null,
        sort: librarySort === "played" ? "recentPlayed" : librarySort,
        onlyFavorites: libraryFilter.onlyFavorites ?? false,
        highRated: libraryFilter.highRated ?? false,
        limit: 500,
      });
      setLibraryItems(items);
      mergeUpdatedItems(items, selectedItemIdRef.current ?? undefined);
      setFolderEntries([]);
      setSelectedFolder(null);
      setFolderFiles([]);
      setLibraryStatus(`\u627e\u5230 ${items.length} \u4e2a\u6761\u76ee\u3002`);
    } catch (error) {
      setLibraryStatus(`\u8bfb\u53d6\u5a92\u4f53\u5e93\u5931\u8d25\uff1a${String(error)}`);
    }
  }  async function loadManagement() {
    setManagementStatus("\u6b63\u5728\u8bfb\u53d6\u7ba1\u7406\u4e2d\u5fc3...");
    try {
      const items = await invoke<ManagementItem[]>("list_management_items", {
        query: managementQuery.trim() || null,
        status: managementFilter,
        mediaType: null,
        limit: 400,
      });
      setManagementItems(items);
      setSelectedManagementIds((previous) => new Set([...previous].filter((id) => items.some((entry) => entry.item.id === id))));
      setManagementStatus(`\u7ba1\u7406\u4e2d\u5fc3\u8f7d\u5165 ${items.length} \u4e2a\u6761\u76ee\u3002`);
    } catch (error) {
      setManagementStatus(`\u8bfb\u53d6\u7ba1\u7406\u4e2d\u5fc3\u5931\u8d25\uff1a${String(error)}`);
    }
  }

  function metadataPayload(mediaItemId: number) {
    return {
      mediaItemId,
      tmdbApiKey: tmdbApiKey.trim() || null,
      bangumiToken: bangumiToken.trim() || null,
      language: metadataLanguage || "zh-CN",
    };
  }

  function toggleManagementSelection(id: number) {
    setSelectedManagementIds((previous) => {
      const next = new Set(previous);
      if (next.has(id)) next.delete(id); else next.add(id);
      return next;
    });
  }

  function selectAllManagement() { setSelectedManagementIds(new Set(managementItems.map((entry) => entry.item.id))); }
  function clearManagementSelection() { setSelectedManagementIds(new Set()); }

  async function refreshAfterManagement(message: string) {
    await Promise.all([loadPersistedLibrary(), loadManagement()]);
    setManagementStatus(message);
  }

  async function batchIdentifySelected() {
    const targets = managementItems.filter((entry) => selectedManagementIds.has(entry.item.id));
    if (!targets.length) { setManagementStatus("\u8bf7\u5148\u9009\u62e9\u8981\u8bc6\u522b\u7684\u6761\u76ee\u3002"); return; }
    setIsManaging(true);
    setManagementStatus(`\u6b63\u5728\u6279\u91cf\u8bc6\u522b ${targets.length} \u4e2a\u6761\u76ee...`);
    try {
      for (const entry of targets) await invoke<MetadataCandidate[]>("search_metadata_candidates", metadataPayload(entry.item.id));
      await refreshAfterManagement(`\u6279\u91cf\u8bc6\u522b\u5b8c\u6210\uff1a${targets.length} \u4e2a\u6761\u76ee\u3002`);
    } catch (error) {
      setManagementStatus(`\u6279\u91cf\u8bc6\u522b\u5931\u8d25\uff1a${String(error)}`);
    } finally {
      setIsManaging(false);
    }
  }

  async function batchAcceptRecommended() {
    const targets = managementItems.filter((entry) => selectedManagementIds.has(entry.item.id) && entry.bestCandidate?.id);
    if (!targets.length) { setManagementStatus("\u6240\u9009\u6761\u76ee\u6ca1\u6709\u53ef\u63a5\u53d7\u7684\u63a8\u8350\u5019\u9009\u3002"); return; }
    setIsManaging(true);
    try {
      setManagementStatus(`\u6b63\u5728\u6279\u91cf\u63a5\u53d7 ${targets.length} \u4e2a\u63a8\u8350...`);
      const metadataMatchIds = targets.map((entry) => entry.bestCandidate?.id).filter((id): id is number => Boolean(id));
      const updated = await invoke<MediaItem[]>("apply_metadata_matches", { metadataMatchIds });
      mergeUpdatedItems(updated, updated[0]?.id);
      await refreshAfterManagement(`\u5df2\u63a5\u53d7 ${targets.length} \u4e2a\u63a8\u8350\u5019\u9009\u3002`);
    } catch (error) {
      setManagementStatus(`\u6279\u91cf\u786e\u8ba4\u5931\u8d25\uff1a${String(error)}`);
    } finally {
      setIsManaging(false);
    }
  }

  async function ignoreSelectedCandidates() {
    const targets = managementItems.filter((entry) => selectedManagementIds.has(entry.item.id) && entry.bestCandidate?.id);
    if (!targets.length) { setManagementStatus("\u6240\u9009\u6761\u76ee\u6ca1\u6709\u53ef\u5ffd\u7565\u5019\u9009\u3002"); return; }
    setIsManaging(true);
    try {
      for (const entry of targets) await invoke("set_metadata_match_status", { metadataMatchId: entry.bestCandidate?.id, status: "ignored" });
      await refreshAfterManagement(`\u5df2\u5ffd\u7565 ${targets.length} \u4e2a\u5019\u9009\u3002`);
    } catch (error) {
      setManagementStatus(`\u5ffd\u7565\u5019\u9009\u5931\u8d25\uff1a${String(error)}`);
    } finally {
      setIsManaging(false);
    }
  }

  async function markSelectedType(mediaType: MediaKind) {
    const targets = managementItems.filter((entry) => selectedManagementIds.has(entry.item.id));
    if (!targets.length) { setManagementStatus("\u8bf7\u5148\u9009\u62e9\u8981\u6539\u7c7b\u578b\u7684\u6761\u76ee\u3002"); return; }
    setIsManaging(true);
    try {
      for (const entry of targets) await invoke("set_media_item_type", { mediaItemId: entry.item.id, mediaType });
      await refreshAfterManagement(`\u5df2\u5c06 ${targets.length} \u4e2a\u6761\u76ee\u6807\u8bb0\u4e3a ${kindLabel(mediaType)}\u3002`);
    } catch (error) {
      setManagementStatus(`\u4fee\u6539\u7c7b\u578b\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    } finally {
      setIsManaging(false);
    }
  }

  async function applyManagementCandidate(candidate: MetadataCandidate) {
    if (!candidate.id) return;
    try {
      const updated = await invoke<MediaItem>("apply_metadata_match", { metadataMatchId: candidate.id });
      mergeUpdatedItems([updated], updated.id);
      await refreshAfterManagement("\u5df2\u5e94\u7528\u5019\u9009\u5e76\u5199\u5165\u7528\u6237\u4fee\u6b63\u3002");
    } catch (error) {
      setManagementStatus(`\u5e94\u7528\u5019\u9009\u5931\u8d25\uff1a${String(error)}`);
    }
  }

  function openManagementEdit(item: MediaItem) {
    setEditingItem(item);
    transitionToScreen("managementEdit");
  }

  function closeManagementEdit() {
    setEditingItem(null);
    transitionToScreen("management");
  }

  async function saveManualEdit(draft: ManualEditDraft) {
    try {
      await invoke("update_media_item_manual", {
        mediaItemId: draft.id,
        mediaType: draft.mediaType,
        title: draft.title,
        originalTitle: draft.originalTitle || null,
        year: draft.year ? Number(draft.year) : null,
        overview: draft.overview || null,
        rating: draft.rating ? Number(draft.rating) : null,
        countries: draft.countries || null,
        genres: draft.genres || null,
        posterPath: draft.posterPath || null,
        backdropPath: draft.backdropPath || null,
      });
      setEditingItem(null);
      transitionToScreen("management");
      await refreshAfterManagement("\u624b\u52a8\u7f16\u8f91\u5df2\u4fdd\u5b58\u5230\u7528\u6237\u4fee\u6b63\u3002");
    } catch (error) {
      setManagementStatus(`\u4fdd\u5b58\u7f16\u8f91\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function chooseImageFile() {
    const selected = await open({ directory: false, multiple: false, title: "\u9009\u62e9\u56fe\u7247", filters: [{ name: "\u56fe\u7247", extensions: ["jpg", "jpeg", "png", "webp"] }] });
    return typeof selected === "string" ? selected : null;
  }

  async function restoreArtwork(itemId: number, kind: "poster" | "backdrop") {
    try {
      await invoke("restore_automatic_artwork", { mediaItemId: itemId, kind });
      await refreshAfterManagement("\u5df2\u6062\u590d\u81ea\u52a8\u56fe\u7247\u9009\u62e9\u3002");
    } catch (error) {
      setManagementStatus(`\u6062\u590d\u81ea\u52a8\u56fe\u7247\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function mergeSelectedIntoTarget() {
    const source = [...selectedManagementIds][0];
    const target = Number(mergeTargetId);
    if (!source || !target) { setManagementStatus("\u8bf7\u9009\u62e9\u4e00\u4e2a\u6e90\u6761\u76ee\u5e76\u8f93\u5165\u76ee\u6807\u6761\u76ee ID\u3002"); return; }
    try {
      await invoke("merge_media_items", { sourceItemId: source, targetItemId: target });
      clearManagementSelection();
      await refreshAfterManagement("\u5408\u5e76\u5b8c\u6210\uff0c\u6e90\u6761\u76ee\u7684\u6587\u4ef6\u5df2\u5f52\u5165\u76ee\u6807\u6761\u76ee\u3002");
    } catch (error) {
      setManagementStatus(`\u5408\u5e76\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function splitFirstFile(entry: ManagementItem) {
    if (!entry.sampleFilePath) { setManagementStatus("\u8fd9\u4e2a\u6761\u76ee\u6ca1\u6709\u53ef\u62c6\u5206\u6587\u4ef6\u3002"); return; }
    try {
      await invoke("split_media_file_to_new_item", { mediaFilePath: entry.sampleFilePath });
      await refreshAfterManagement("\u5df2\u5c06\u6837\u4f8b\u6587\u4ef6\u62c6\u6210\u65b0\u6761\u76ee\u3002");
    } catch (error) {
      setManagementStatus(`\u62c6\u5206\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function ignoreFirstFile(entry: ManagementItem) {
    if (!entry.sampleFilePath) { setManagementStatus("\u8fd9\u4e2a\u6761\u76ee\u6ca1\u6709\u53ef\u5ffd\u7565\u6587\u4ef6\u3002"); return; }
    try {
      await invoke("ignore_media_file", { mediaFilePath: entry.sampleFilePath });
      await refreshAfterManagement("\u5df2\u5ffd\u7565\u6837\u4f8b\u6587\u4ef6\uff0c\u540e\u7eed\u5217\u8868\u4e0d\u4f1a\u6309 present \u663e\u793a\u3002");
    } catch (error) {
      setManagementStatus(`\u5ffd\u7565\u6587\u4ef6\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function chooseDirectoriesAndScan() {
    const selected = await open({ directory: true, multiple: true, title: "\u9009\u62e9\u5f71\u89c6\u76ee\u5f55" });
    const roots = Array.isArray(selected) ? selected : selected ? [selected] : [];
    if (roots.length) await scanDirectories(roots);
  }

  async function choosePlayerExecutable() {
    const selected = await open({ directory: false, multiple: false, title: "\u9009\u62e9\u64ad\u653e\u5668\u53ef\u6267\u884c\u6587\u4ef6", filters: [{ name: "\u64ad\u653e\u5668", extensions: ["exe"] }] });
    if (typeof selected === "string") setPlayerPath(selected);
  }

  async function scanDirectories(roots: string[]) {
    if (!roots.length) { setStatus("\u8bf7\u5148\u6dfb\u52a0\u5a92\u4f53\u76ee\u5f55\u3002"); return; }
    const wasFirstRunScan = mediaSources.length === 0 && mediaItems.length === 0;
    startupMaintenanceStartedRef.current = true;
    firstRunBuildActiveRef.current = wasFirstRunScan;
    setInitialScanReadyToEnter(false);
    libraryBuildStopRequestedRef.current = false;
    metadataInteractiveModeRef.current = false;
    setIsScanning(true);
    const initialSteps = updateLibraryBuildStep(buildLibraryBuildSteps(uiLanguage), "scan", {
      status: "running",
      completed: 0,
      total: roots.length,
      detail: uiLabel(uiLanguage, `正在扫描 ${roots.length} 个媒体目录。`, `Scanning ${roots.length} media folders.`),
    });
    setLibraryBuild({
      active: true,
      minimized: false,
      phase: "scanning",
      title: uiLabel(uiLanguage, "\u6b63\u5728\u626b\u63cf\u672c\u5730\u5f71\u89c6\u5e93", "Scanning local library"),
      detail: uiLabel(uiLanguage, "\u6b63\u5728\u8bfb\u53d6\u89c6\u9891\u6587\u4ef6\u3001\u672c\u5730\u56fe\u7247\u548c\u5206\u7ec4\u4fe1\u606f\u3002", "Reading video files, local artwork, and groups."),
      total: roots.length,
      completed: 0,
      canEnter: false,
      canStop: true,
      canResume: false,
      error: null,
      steps: initialSteps,
    });
    setStatus("\u6b63\u5728\u626b\u63cf\u89c6\u9891\u6587\u4ef6\u548c\u672c\u5730\u56fe\u7247...");
    try {
      const files = await invoke<MediaFile[]>("scan_media_roots", { roots });
      setMediaFiles(files);
      setLibraryBuild((current) => ({
        ...current,
        phase: "local",
        title: uiLabel(uiLanguage, "\u6b63\u5728\u5199\u5165\u672c\u5730\u5a92\u4f53\u5e93", "Writing local library"),
        detail: uiLabel(uiLanguage, `\u5df2\u53d1\u73b0 ${files.length} \u4e2a\u89c6\u9891\u6587\u4ef6\u3002`, `Found ${files.length} video files.`),
        completed: roots.length,
        total: roots.length,
        canEnter: false,
        steps: updateLibraryBuildStep(updateLibraryBuildStep(current.steps, "scan", {
          status: "done",
          completed: roots.length,
          total: roots.length,
          detail: uiLabel(uiLanguage, `扫描完成，发现 ${files.length} 个视频文件。`, `Scan complete; found ${files.length} video files.`),
        }), "local", {
          status: "running",
          completed: 0,
          total: files.length,
          detail: uiLabel(uiLanguage, "正在聚合电影、剧集、季和集。", "Grouping movies, series, seasons, and episodes."),
        }),
      }));
      const persistedItems = await refreshPersistedLibraryAfterScan(files);
      const stableItemCount = persistedItems.length;
      setLibraryBuild((current) => ({
        ...current,
        steps: updateLibraryBuildStep(current.steps, "local", {
          status: "done",
          completed: stableItemCount,
          total: stableItemCount,
          detail: uiLabel(uiLanguage, `本地库已建立：${stableItemCount} 个媒体条目，${files.length} 个视频文件。`, `Local library built with ${stableItemCount} media items and ${files.length} video files.`),
        }),
      }));
      let metadataRunning = false;
      if (stableItemCount && !libraryBuildStopRequestedRef.current) {
        metadataRunning = await runInitialMetadataBuild(stableItemCount);
      }
      const stopped = libraryBuildStopRequestedRef.current;
      setLibraryBuild((current) => ({
        ...current,
        phase: stopped ? "stopping" : metadataRunning ? "metadata" : "complete",
        title: stopped ? uiLabel(uiLanguage, "\u5df2\u505c\u6b62\u5efa\u5e93", "Library build stopped") : metadataRunning ? uiLabel(uiLanguage, "\u672c\u5730\u5e93\u5df2\u53ef\u4f7f\u7528", "Local library is ready") : uiLabel(uiLanguage, "\u5a92\u4f53\u5e93\u5df2\u5c31\u7eea", "Library is ready"),
        detail: metadataRunning ? uiLabel(uiLanguage, "\u672c\u5730\u5e93\u5df2\u53ef\u6d4f\u89c8\uff0c\u8d44\u6599\u8865\u5168\u5c06\u5728\u540e\u53f0\u7ee7\u7eed\u3002", "The local library is browseable; metadata completion continues in the background.") : stableItemCount ? uiLabel(uiLanguage, `本地库已建立：${stableItemCount} 个媒体条目，${files.length} 个视频文件。`, `Local library built with ${stableItemCount} media items and ${files.length} video files.`) : uiLabel(uiLanguage, "\u6ca1\u6709\u53d1\u73b0\u652f\u6301\u7684\u89c6\u9891\u6587\u4ef6\u3002", "No supported video files were found."),
        canEnter: true,
        canStop: metadataRunning,
        canResume: false,
        steps: current.steps.map((step) => step.status === "running" && step.id !== "metadata" ? { ...step, status: stopped ? "stopped" : "done" } : step),
      }));
      setStatus(stableItemCount ? `扫描完成：${stableItemCount} 个媒体条目，${files.length} 个视频文件。` : files.length ? `扫描完成：发现 ${files.length} 个视频文件，暂未形成媒体条目。` : "\u6ca1\u6709\u53d1\u73b0\u652f\u6301\u7684\u89c6\u9891\u6587\u4ef6\u3002");
    } catch (error) {
      firstRunBuildActiveRef.current = false;
      const message = friendlyErrorMessage(error);
      setStatus(message);
      setLibraryBuild((current) => ({
        ...current,
        phase: "failed",
        title: uiLabel(uiLanguage, "\u5efa\u5e93\u5931\u8d25", "Library build failed"),
        detail: message,
        canEnter: mediaItems.length > 0,
        canStop: false,
        canResume: false,
        error: message,
        steps: current.steps.map((step) => step.status === "running" ? { ...step, status: "failed", detail: message } : step),
      }));
    } finally {
      setIsScanning(false);
    }
  }

  async function refreshPersistedLibraryAfterScan(scannedFiles: MediaFile[]): Promise<MediaItem[]> {
    try {
      const [sources, items, personal] = await Promise.all([invoke<MediaSource[]>("list_media_sources"), invoke<MediaItem[]>("list_media_items"), invoke<PersonalSections>("list_personal_sections")]);
      setMediaSources(sources);
      setMediaItems(items);
      setPersonalSections(personal);
      setSelectedItemIndex(0);
      return items;
    } catch {
      setMediaFiles(scannedFiles);
      return [];
    }
  }

  async function openDetail(item: MediaItem, preferredFilePath?: string) {
    if (screen === "library") {
      libraryReturnStateRef.current = {
        itemId: item.id,
        scrollY: window.scrollY,
        filterId: libraryFilter.id,
        query: libraryQuery,
        sort: librarySort,
      };
    }
    rememberActiveMedia(item.id);
    setPreviousScreen(screen === "detail" ? previousScreen : screen);
    transitionToScreen("detail");
    setDetailItem(item);
    setDetailFiles([]);
    setSelectedFilePath("");
    setMetadataCandidates([]);
    setBackgroundAssets([]);
    setRelatedSeasons([]);
    setSelectedBackgroundPath(null);
    setFileWatchStates([]);
    setMetadataStatus("\u6b63\u5728\u8f7d\u5165\u8054\u7f51\u5019\u9009...");
    setStatus(`\u6b63\u5728\u8f7d\u5165\u300a${item.title}\u300b\u7684\u6587\u4ef6\u548c\u56fe\u7247...`);
    try {
      const [freshItem, files, candidates, fileStates, artworkAssets, seasons] = await Promise.all([
        invoke<MediaItem>("get_media_item", { mediaItemId: item.id }),
        invoke<MediaFile[]>("list_media_files_for_item", { mediaItemId: item.id }),
        invoke<MetadataCandidate[]>("list_metadata_matches", { mediaItemId: item.id }).catch(() => []),
        invoke<FileWatchState[]>("list_file_watch_states_for_item", { mediaItemId: item.id }).catch(() => []),
        invoke<ArtworkAsset[]>("list_artwork_assets_for_item", { mediaItemId: item.id }).catch(() => []),
        invoke<MediaItem[]>("list_related_season_items", { mediaItemId: item.id }).catch(() => []),
      ]);
      setDetailItem(freshItem);
      mergeUpdatedItems([freshItem], freshItem.id);
      rememberActiveMedia(freshItem.id);
      setDetailFiles(files);
      const preferredFile = preferredFilePath ? files.find((file) => file.path === preferredFilePath) : undefined;
      const existingSelection = selectedFilePath && files.some((file) => file.path === selectedFilePath) ? selectedFilePath : "";
      setSelectedFilePath((preferredFile?.path ?? existingSelection) || files[0]?.path || "");
      setMetadataCandidates(candidates);
      setBackgroundAssets(artworkAssets);
      setRelatedSeasons(seasons.length ? seasons : [freshItem]);
      setSelectedBackgroundPath(pickRandomBackgroundPath(freshItem, files, artworkAssets));
      setFileWatchStates(fileStates);
      setMetadataStatus(candidates.length ? `\u5df2\u8f7d\u5165 ${candidates.length} \u4e2a\u8054\u7f51\u5019\u9009\u3002` : "\u6682\u65e0\u8054\u7f51\u5019\u9009\u3002");
    } catch (error) {
      setMetadataStatus(`\u8f7d\u5165\u5019\u9009\u5931\u8d25\uff1a${String(error)}`);
    }
  }

  function selectHomeItem(item: MediaItem | undefined, options: HomeSelectOptions = {}) {
    if (!item) return;
    if (options.userInitiated) {
      homeUserSelectedRef.current = true;
      homeInitialSelectionPendingRef.current = false;
      homeAutoFollowFirstItemRef.current = false;
    }
    setHomePreviewItemId(null);
    setHomeHeroItemId(item.id);
    const nextHomeIndex = homeItems.findIndex((entry) => entry.id === item.id);
    if (nextHomeIndex >= 0) homeSelectedIndexRef.current = nextHomeIndex;
    const nextIndex = mediaItems.findIndex((entry) => entry.id === item.id);
    if (nextIndex >= 0) {
      selectedItemIdRef.current = item.id;
      setSelectedItemIndex(nextIndex);
    }
    if (options.center && nextHomeIndex >= 0) homeSelectedIndexRef.current = nextHomeIndex;
  }

  function rememberActiveMedia(itemId: number | null) {
    if (itemId == null) return;
    selectedItemIdRef.current = itemId;
    setHomeHeroItemId(itemId);
    const nextIndex = mediaItems.findIndex((entry) => entry.id === itemId);
    if (nextIndex >= 0) setSelectedItemIndex(nextIndex);
    const nextHomeIndex = homeItems.findIndex((entry) => entry.id === itemId);
    if (nextHomeIndex >= 0) homeSelectedIndexRef.current = nextHomeIndex;
  }

  function scheduleHomeSelect(item: MediaItem | undefined, options: HomeSelectOptions = {}) {
    pendingHomeSelectRef.current = { item, options };
    if (homeSelectFrameRef.current) return;
    homeSelectFrameRef.current = window.requestAnimationFrame(() => {
      homeSelectFrameRef.current = 0;
      const pending = pendingHomeSelectRef.current;
      pendingHomeSelectRef.current = null;
      selectHomeItem(pending?.item, pending?.options);
    });
  }

  function changeHomeFilter(filterId: HomeFilterId) {
    homeUserSelectedRef.current = true;
    homeInitialSelectionPendingRef.current = false;
    homeAutoFollowFirstItemRef.current = false;
    setHomeFilterId(filterId);
    setHomePreviewItemId(null);
    homeRailScrollPositionsRef.current[filterId] = 0;
    homeSelectedIndexRef.current = 0;
    const nextItems = buildHomeRailItems(mediaItems, personalSections, filterId, homeShuffleSeed);
    setHomeHeroItemId(nextItems[0]?.id ?? null);
    selectHomeItem(nextItems[0], { userInitiated: true });
  }
  function closeDetail() {
    if (detailItem) rememberActiveMedia(detailItem.id);
    transitionToScreen(previousScreen === "detail" ? "home" : previousScreen);
    setDetailItem(null);
    setDetailFiles([]);
    setSelectedFilePath("");
    setMetadataCandidates([]);
    setBackgroundAssets([]);
    setRelatedSeasons([]);
    setSelectedBackgroundPath(null);
    setFileWatchStates([]);
  }

  function openLibraryCategory(filter: LibraryFilter) {
    setLibraryFilter(filter);
    transitionToScreen("library");
  }

  async function searchMetadataForItem(item: MediaItem) {
    setMetadataSearchTargetId(item.id);
    setMetadataStatus("\u6b63\u5728\u8054\u7f51\u641c\u7d22 TMDB / Bangumi \u5019\u9009...");
    try {
      const candidates = await invoke<MetadataCandidate[]>("search_metadata_candidates", metadataPayload(item.id));
      setMetadataCandidates(candidates);
      setMetadataStatus(candidates.length ? `\u627e\u5230 ${Math.min(candidates.length, 6)} \u4e2a\u5019\u9009\uff0c\u6309\u7f6e\u4fe1\u5ea6\u4ece\u9ad8\u5230\u4f4e\u6392\u5e8f\u3002` : "\u6ca1\u6709\u627e\u5230\u5019\u9009\u3002\u53ef\u5728\u8bbe\u7f6e\u91cc\u7684\u5a92\u4f53\u7ba1\u7406\u4e2d\u624b\u52a8\u4fee\u6b63\u3002");
    } catch (error) {
      setMetadataStatus(`\u8054\u7f51\u8bc6\u522b\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    } finally {
      setMetadataSearchTargetId(null);
    }
  }

  async function applyDetailCandidate(candidate: MetadataCandidate) {
    if (!candidate.id || !detailItem) return;
    try {
      const updated = await invoke<MediaItem>("apply_metadata_match", { metadataMatchId: candidate.id });
      applyUpdatedItem(updated);
      await openDetail(updated, selectedFilePath);
      setMetadataStatus(uiLabel(uiLanguage, "\u5df2\u5e94\u7528\u5019\u9009\u3002", "Metadata match applied."));
    } catch (error) {
      setMetadataStatus(`\u5e94\u7528\u5019\u9009\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function ignoreDetailCandidate(candidate: MetadataCandidate) {
    if (!candidate.id) return;
    try {
      await invoke("ignore_metadata_match", { metadataMatchId: candidate.id });
      setMetadataCandidates((current) => current.map((entry) => entry.id === candidate.id ? { ...entry, status: "ignored" } : entry));
      setMetadataStatus(uiLabel(uiLanguage, "\u5df2\u5ffd\u7565\u8fd9\u4e2a\u5339\u914d\u5019\u9009\u3002", "This match option has been ignored."));
    } catch (error) {
      setMetadataStatus(`\u5ffd\u7565\u5019\u9009\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function cacheArtwork(candidate: MetadataCandidate, kind: "poster" | "backdrop", urlOverride?: string) {
    if (!candidate.id) return;
    const url = urlOverride ?? (kind === "poster" ? candidate.posterUrl : candidate.backdropUrl);
    if (!url) return;
    setMetadataStatus("\u6b63\u5728\u7f13\u5b58\u56fe\u7247...");
    try {
      await invoke("cache_metadata_artwork", { metadataMatchId: candidate.id, url, provider: candidate.provider, externalId: candidate.externalId, kind });
      if (detailItem) await openDetail(detailItem);
      setMetadataStatus(kind === "backdrop" ? "\u80cc\u666f\u56fe\u5df2\u7f13\u5b58\uff0c\u53ef\u5728\u80cc\u666f\u9009\u9879\u4e2d\u4f7f\u7528\u3002" : "\u6d77\u62a5\u5df2\u7f13\u5b58\u3002");
    } catch (error) {
      setMetadataStatus(`\u7f13\u5b58\u56fe\u7247\u5931\u8d25\uff1a${String(error)}`);
    }
  }

  function selectDetailBackground(path: string) {
    if (!detailItem) return;
    setSelectedBackgroundPath(path);
    localStorage.setItem(detailBackgroundPreferenceKey(detailItem.id), path);
  }

  async function launchMediaFile(file: MediaFile, item?: MediaItem) {
    if (!playerPath.trim()) { setStatus("\u8bf7\u5148\u5728\u8bbe\u7f6e\u91cc\u914d\u7f6e\u64ad\u653e\u5668\u8def\u5f84\u3002"); transitionToScreen("settings"); return; }
    try {
      await invoke("launch_video", { playerPath, videoPath: file.path, extraArgs: parsePlayerArgs(playerArgs) });
      setStatus(`\u5df2\u8c03\u7528\u5916\u90e8\u64ad\u653e\u5668\u6253\u5f00\uff1a${file.fileName}`);
      const playbackItemId = item?.id ?? detailItem?.id;
      if (playbackItemId) {
        rememberActiveMedia(playbackItemId);
      }
      window.setTimeout(() => {
        void loadPersistedLibrary(playbackItemId);
        if (detailItem && (!playbackItemId || detailItem.id === playbackItemId)) {
          void openDetail(detailItem, file.path);
        }
      }, 185_000);
    } catch (error) {
      setStatus(`\u64ad\u653e\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function playSelected() {
    if (!selectedDetailFile) { setStatus("\u8fd9\u4e2a\u6761\u76ee\u8fd8\u6ca1\u6709\u53ef\u64ad\u653e\u7684\u89c6\u9891\u6587\u4ef6\u3002"); return; }
    await launchMediaFile(selectedDetailFile, detailItem ?? undefined);
  }

  async function playHomeItem(item: MediaItem) {
    try {
      const [files, fileStates] = detailItem?.id === item.id && detailFiles.length
        ? [detailFiles, fileWatchStates] as const
        : await Promise.all([
          invoke<MediaFile[]>("list_media_files_for_item", { mediaItemId: item.id }),
          invoke<FileWatchState[]>("list_file_watch_states_for_item", { mediaItemId: item.id }),
        ]);
      const file = pickResumeFile(files, fileStates);
      if (!file) { setStatus("\u8fd9\u4e2a\u6761\u76ee\u8fd8\u6ca1\u6709\u53ef\u64ad\u653e\u7684\u89c6\u9891\u6587\u4ef6\u3002"); return; }
      await launchMediaFile(file, item);
    } catch (error) {
      setStatus(`\u64ad\u653e\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }


  function applyUpdatedItem(updated: MediaItem) {
    mergeUpdatedItems([updated], updated.id);
  }

  async function refreshPersonalSections() {
    try {
      setPersonalSections(await invoke<PersonalSections>("list_personal_sections"));
    } catch {
      // The main library refresh will surface persistent errors elsewhere.
    }
  }

  async function toggleFavorite(item: MediaItem) {
    try {
      const updated = await invoke<MediaItem>("set_favorite", { mediaItemId: item.id, favorite: !item.isFavorite });
      applyUpdatedItem(updated);
      await refreshPersonalSections();
      setStatus(updated.isFavorite ? `\u5df2\u6536\u85cf\u300a${updated.title}\u300b\u3002` : `\u5df2\u53d6\u6d88\u6536\u85cf\u300a${updated.title}\u300b\u3002`);
    } catch (error) {
      setStatus(`\u6536\u85cf\u72b6\u6001\u4fdd\u5b58\u5931\u8d25\uff1a${String(error)}`);
    }
  }

  async function setUserRatingForItem(item: MediaItem, rating: number | null) {
    try {
      const updated = await invoke<MediaItem>("set_user_rating", { mediaItemId: item.id, rating });
      applyUpdatedItem(updated);
      await refreshPersonalSections();
      setStatus(rating == null ? `\u5df2\u6e05\u9664\u300a${updated.title}\u300b\u7684\u4e2a\u4eba\u8bc4\u5206\u3002` : `\u5df2\u7ed9\u300a${updated.title}\u300b\u8bc4\u5206 ${rating.toFixed(1)}\u3002`);
    } catch (error) {
      setStatus(`\u8bc4\u5206\u4fdd\u5b58\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function setWatchStateForItem(item: MediaItem, watchState: WatchState, file?: MediaFile) {
    try {
      const updated = await invoke<MediaItem>("set_watch_state", {
        mediaItemId: item.id,
        mediaFilePath: file?.path ?? null,
        watchState,
      });
      applyUpdatedItem(updated);
      await refreshPersonalSections();
      if (detailItem) {
        setFileWatchStates(await invoke<FileWatchState[]>("list_file_watch_states_for_item", { mediaItemId: item.id }));
      }
      setStatus(file ? `\u5df2\u5c06\u300a${file.title}\u300b\u6807\u8bb0\u4e3a ${watchStateLabel(watchState)}\u3002` : `\u5df2\u5c06\u300a${updated.title}\u300b\u6807\u8bb0\u4e3a ${watchStateLabel(watchState)}\u3002`);
    } catch (error) {
      setStatus(`\u89c2\u770b\u72b6\u6001\u4fdd\u5b58\u5931\u8d25\uff1a${String(error)}`);
    }
  }
  async function selectFolder(folder: FolderEntry) {
    setSelectedFolder(folder);
    setFolderFiles([]);
    try {
      setFolderFiles(await invoke<MediaFile[]>("list_media_files_in_folder", { folderPath: folder.folderPath }));
    } catch (error) {
      setLibraryStatus(`璇诲彇鏂囦欢澶瑰け璐ワ細${String(error)}`);
    }
  }

  function savePlayerSettings() {
    localStorage.setItem(PLAYER_PATH_KEY, playerPath);
    localStorage.setItem(PLAYER_ARGS_KEY, playerArgs);
    setStatus("\u64ad\u653e\u5668\u8bbe\u7f6e\u5df2\u4fdd\u5b58\u3002");
  }

  function saveMetadataSettings() {
    localStorage.setItem(METADATA_TMDB_KEY, tmdbApiKey);
    localStorage.setItem(METADATA_BANGUMI_KEY, bangumiToken);
    localStorage.setItem(METADATA_LANGUAGE_KEY, metadataLanguage);
    setStatus(uiLabel(uiLanguage, "\u5143\u6570\u636e\u8bbe\u7f6e\u5df2\u4fdd\u5b58\u3002", "Metadata settings saved."));
    void runAutoMetadataSync("startup");
  }

  function clearTmdbApiKey() {
    setTmdbApiKey("");
    localStorage.removeItem(METADATA_TMDB_KEY);
    setStatus(uiLabel(uiLanguage, "\u5df2\u6e05\u9664\u624b\u52a8 TMDB Key\uff0c\u5c06\u4f7f\u7528\u5185\u7f6e\u914d\u7f6e\u3002", "Manual TMDB key cleared. The built-in configuration will be used."));
  }

  async function refreshCacheInfo() {
    try {
      const nextInfo = await invoke<CacheInfo>("cache_info");
      setCacheInfo(nextInfo);
      setCacheStatus("");
    } catch (error) {
      setCacheStatus(uiLabel(uiLanguage, "\u8bfb\u53d6\u7f13\u5b58\u4fe1\u606f\u5931\u8d25\uff1a", "Failed to read cache info: ") + friendlyErrorMessage(error));
    }
  }

  async function openCacheDirectory() {
    try {
      await invoke("open_cache_directory");
      setCacheStatus(uiLabel(uiLanguage, "\u5df2\u6253\u5f00\u7f13\u5b58\u76ee\u5f55\u3002", "Cache folder opened."));
      await refreshCacheInfo();
    } catch (error) {
      setCacheStatus(uiLabel(uiLanguage, "\u6253\u5f00\u7f13\u5b58\u76ee\u5f55\u5931\u8d25\uff1a", "Failed to open cache folder: ") + friendlyErrorMessage(error));
    }
  }

  async function clearArtworkCache() {
    const confirmed = window.confirm(uiLabel(uiLanguage, "\u6e05\u7406\u56fe\u7247\u7f13\u5b58\uff1f\u4e0d\u4f1a\u5220\u9664\u5a92\u4f53\u6587\u4ef6\uff0c\u4e4b\u540e\u4f1a\u6309\u9700\u91cd\u65b0\u4e0b\u8f7d\u6d77\u62a5\u548c\u6a2a\u56fe\u3002", "Clear artwork cache? Media files will not be deleted. Posters and backdrops can be downloaded again later."));
    if (!confirmed) return;
    try {
      const nextInfo = await invoke<CacheInfo>("clear_artwork_cache");
      setCacheInfo(nextInfo);
      setCacheStatus(uiLabel(uiLanguage, "\u56fe\u7247\u7f13\u5b58\u5df2\u6e05\u7406\u3002", "Artwork cache cleared."));
      await loadPersistedLibrary();
    } catch (error) {
      setCacheStatus(uiLabel(uiLanguage, "\u6e05\u7406\u56fe\u7247\u7f13\u5b58\u5931\u8d25\uff1a", "Failed to clear artwork cache: ") + friendlyErrorMessage(error));
    }
  }

  function rescanAllSources() {
    void scanDirectories(mediaSources.map((source) => source.path));
  }

  async function runPowerAction(action: PowerAction) {
    if (action === "exit") {
      await handleExitRequest();
      return;
    }
    const message = action === "shutdown"
      ? uiLabel(uiLanguage, "\u786e\u5b9a\u5173\u95ed\u7535\u6e90\uff1f\u8bbe\u5907\u4f1a\u7acb\u5373\u5173\u673a\u3002", "Power off now? This device will shut down immediately.")
      : uiLabel(uiLanguage, "\u786e\u5b9a\u8ba9\u8bbe\u5907\u8fdb\u5165\u4f11\u7720\uff1f", "Put this device to sleep?");
    const confirmed = window.confirm(message);
    if (!confirmed) return;
    try {
      await invoke("system_power_action", { action });
    } catch (error) {
      setStatus(`\u7535\u6e90\u64cd\u4f5c\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function handleExitRequest() {
    if (exitBehavior === "tray") {
      await minimizeAppToTray();
      return;
    }
    if (exitBehavior === "exit") {
      await exitAppDirectly();
      return;
    }
    setRememberExitChoice(false);
    setExitPromptVisible(true);
  }

  async function chooseExitPrompt(minimizeToTray: boolean) {
    setExitPromptVisible(false);
    if (rememberExitChoice) {
      setExitBehavior(minimizeToTray ? "tray" : "exit");
    }
    if (minimizeToTray) {
      await minimizeAppToTray();
    } else {
      await exitAppDirectly();
    }
  }

  async function minimizeAppToTray() {
    try {
      setTrayMode(true);
      await invoke("minimize_to_tray");
    } catch (error) {
      setTrayMode(false);
      setStatus(`\u6700\u5c0f\u5316\u5230\u6258\u76d8\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  async function exitAppDirectly() {
    try {
      await invoke("exit_application");
    } catch (error) {
      setStatus(`\u9000\u51fa\u5931\u8d25\uff1a${friendlyErrorMessage(error)}`);
    }
  }

  function showTransientNotice(message: string) {
    setTransientNotice(message);
    if (transientNoticeTimerRef.current) window.clearTimeout(transientNoticeTimerRef.current);
    transientNoticeTimerRef.current = window.setTimeout(() => {
      setTransientNotice("");
      transientNoticeTimerRef.current = 0;
    }, 1800);
  }

  function minimizeLibraryBuild() {
    firstRunBuildActiveRef.current = false;
    metadataInteractiveModeRef.current = true;
    setLibraryBuild((current) => ({ ...current, minimized: true }));
  }

  function restoreLibraryBuild() {
    metadataInteractiveModeRef.current = false;
    setLibraryBuild((current) => ({ ...current, minimized: false }));
  }

  function stopLibraryBuild() {
    libraryBuildStopRequestedRef.current = true;
    void invoke("cancel_metadata_worker").catch((error) => console.warn("Cancel metadata worker failed", error));
    setLibraryBuild((current) => ({
      ...current,
      phase: "paused",
      title: uiLabel(uiLanguage, "\u540e\u53f0\u4efb\u52a1\u5df2\u6682\u505c", "Background work paused"),
      detail: uiLabel(uiLanguage, "\u5f53\u524d\u8bf7\u6c42\u5b8c\u6210\u540e\u6682\u505c\uff0c\u5269\u4f59\u4efb\u52a1\u4f1a\u4fdd\u7559\u5230\u961f\u5217\u4e2d\u3002", "The current request will finish, then remaining work stays in the queue."),
      canStop: false,
      canResume: true,
      canEnter: true,
      steps: current.steps.map((step) => step.status === "running" ? { ...step, status: "stopped" } : step),
    }));
  }

  async function resumeLibraryBuild() {
    libraryBuildStopRequestedRef.current = false;
    try {
      showTransientNotice(uiLabel(uiLanguage, "\u6b63\u5728\u6062\u590d\u8d44\u6599\u8865\u5168...", "Resuming metadata completion..."));
      await resumeMetadataWorker("settings");
      const worker = await invoke<MetadataWorkerStatus>("metadata_worker_status");
      if (worker.running) {
        showTransientNotice(uiLabel(uiLanguage, "\u8d44\u6599\u8865\u5168\u5df2\u7ee7\u7eed\u3002", "Metadata completion resumed."));
      } else if (worker.pendingItems > 0 || worker.deferredItems > 0 || worker.failedItems > 0) {
        showTransientNotice(uiLabel(uiLanguage, "\u6b63\u5728\u51c6\u5907\u7ee7\u7eed\uff0c\u8bf7\u7a0d\u540e\u518d\u8bd5\u3002", "Preparing to continue; try again shortly."));
      } else {
        showTransientNotice(uiLabel(uiLanguage, "\u6ca1\u6709\u9700\u8981\u7ee7\u7eed\u7684\u8d44\u6599\u4efb\u52a1\u3002", "No metadata tasks need to continue."));
      }
    } catch (error) {
      showTransientNotice(uiLabel(uiLanguage, "\u7ee7\u7eed\u5931\u8d25\uff0c\u8bf7\u7a0d\u540e\u518d\u8bd5\u3002", "Resume failed; try again shortly."));
      console.warn("Resume metadata worker failed", error);
    }
  }

  function closeLibraryBuild() {
    firstRunBuildActiveRef.current = false;
    setLibraryBuild((current) => ({ ...current, active: false, minimized: false }));
  }

  function enterLibraryAfterInitialScan() {
    firstRunBuildActiveRef.current = false;
    setInitialScanReadyToEnter(false);
    homeInitialSelectionPendingRef.current = true;
    homeAutoFollowFirstItemRef.current = true;
    homeUserSelectedRef.current = false;
    setHomePreviewItemId(null);
    homeRailScrollPositionsRef.current[homeFilterId] = 0;
    const firstHomeItem = buildHomeRailItems(mediaItems, personalSections, homeFilterId, homeShuffleSeed)[0];
    if (firstHomeItem) {
      selectedItemIdRef.current = firstHomeItem.id;
      homeSelectedIndexRef.current = 0;
      setHomeHeroItemId(firstHomeItem.id);
      const nextIndex = mediaItems.findIndex((item) => item.id === firstHomeItem.id);
      if (nextIndex >= 0) setSelectedItemIndex(nextIndex);
    }
    transitionToScreen("home");
    minimizeLibraryBuild();
  }

  const detailBackdrop = detailItem ? selectedBackgroundPath || detailItem.backdropPath || detailItem.posterPath || selectedDetailFile?.backdropPath || selectedDetailFile?.posterPath : null;
  const homeBackdrop = homeBackdropPath || homeHeroItem?.backdropPath || homeHeroItem?.posterPath || mediaFiles[0]?.backdropPath || mediaFiles[0]?.posterPath;
  const selectedBackdrop = screen === "detail" ? detailBackdrop : screen === "home" && !showOnboarding ? homeBackdrop : null;
  const selectedBackdropIsPoster = Boolean(selectedBackdrop && (
    selectedBackdrop === detailItem?.posterPath
    || selectedBackdrop === selectedDetailFile?.posterPath
    || selectedBackdrop === homeHeroItem?.posterPath
    || selectedBackdrop === mediaFiles[0]?.posterPath
  ));

  return (
    <main className={`appShell launch-${launchIntro}`}>
      {selectedBackdrop ? <div className={selectedBackdropIsPoster ? "localBackdrop isPosterBackdrop" : "localBackdrop isWideBackdrop"} style={{ backgroundImage: `url("${toAssetUrl(selectedBackdrop)}")` }} /> : null}
      <div className="ambientLayer" />
      {launchIntro !== "done" ? <LaunchIntro mode={launchIntro} /> : null}
      {screen !== "management" && screen !== "managementEdit" ? <AppNav screen={screen} summary={librarySummary(mediaSources, mediaItems, uiLanguage)} sourceCount={mediaSources.length} itemCount={mediaItems.length} groupedItems={groupedItems} metrics={statusMetrics} isScanning={isScanning} buildState={libraryBuild} powerMenuSignal={powerMenuSignal} language={uiLanguage} onScreenChange={transitionToScreen} onPowerAction={runPowerAction} onBuildRestore={restoreLibraryBuild} onBuildStop={stopLibraryBuild} onBuildResume={resumeLibraryBuild} onBuildClose={closeLibraryBuild} /> : null}
      <div className="screenViewport">
        <div key={screen} className="screenPane">
          {screen === "home" && (showOnboarding ? <Onboarding isScanning={isScanning} status={status} language={uiLanguage} readyToEnter={initialScanReadyToEnter} itemCount={mediaItems.length} onChooseDirectories={chooseDirectoriesAndScan} onEnterLibrary={enterLibraryAfterInitialScan} /> : <HomeView selectedItem={homeHeroItem} focusedItem={homeSelectedItem} items={homeItems} allItems={mediaItems} personalSections={personalSections} groupedItems={groupedItems} titleSuffixContext={titleSuffixContext} activeFilterId={homeFilterId} isScanning={isScanning} language={uiLanguage} selectedItemIndex={homeSelectedIndex} getRailScrollPosition={getHomeRailScrollPosition} onRailScrollPositionChange={setHomeRailScrollPosition} onSelect={selectHomeItem} onOpen={openDetail} onPlay={playHomeItem} onFilterChange={changeHomeFilter} />)}
          {screen === "library" && <LibraryView items={libraryItems} filter={libraryFilter} filters={BASE_LIBRARY_FILTERS} facets={facets} query={libraryQuery} sort={librarySort} status={libraryStatus} language={uiLanguage} titleSuffixContext={titleSuffixContext} onFilterChange={setLibraryFilter} onQueryChange={setLibraryQuery} onSortChange={setLibrarySort} onOpen={openDetail} />}
          {screen === "management" && <ManagementView items={managementItems} status={managementStatus} filter={managementFilter} query={managementQuery} selectedIds={selectedManagementIds} isManaging={isManaging} mergeTargetId={mergeTargetId} titleSuffixContext={titleSuffixContext} onBack={() => transitionToScreen("settings")} onFilterChange={setManagementFilter} onQueryChange={setManagementQuery} onToggleSelection={toggleManagementSelection} onSelectAll={selectAllManagement} onClearSelection={clearManagementSelection} onBatchIdentify={batchIdentifySelected} onBatchAccept={batchAcceptRecommended} onIgnoreCandidates={ignoreSelectedCandidates} onMarkType={markSelectedType} onApplyCandidate={applyManagementCandidate} onEdit={openManagementEdit} onRestoreArtwork={restoreArtwork} onMergeTargetChange={setMergeTargetId} onMerge={mergeSelectedIntoTarget} onSplit={splitFirstFile} onIgnoreFile={ignoreFirstFile} />}
          {screen === "managementEdit" && editingItem ? <ManagementEditPage item={editingItem} titleSuffixContext={titleSuffixContext} onBack={closeManagementEdit} onSave={saveManualEdit} onChooseImage={chooseImageFile} /> : null}
          {screen === "settings" && <SettingsView mediaSources={mediaSources} players={players} playerPath={playerPath} playerArgs={playerArgs} tmdbApiKey={tmdbApiKey} bangumiToken={bangumiToken} metadataLanguage={metadataLanguage} uiLanguage={uiLanguage} windowMode={windowMode} exitBehavior={exitBehavior} metadataRuntime={metadataRuntime} cacheInfo={cacheInfo} cacheStatus={cacheStatus} isScanning={isScanning} status={status} uiSoundEnabled={uiSoundEnabled} uiSoundVolume={uiSoundVolume} onUiSoundEnabledChange={setUiSoundEnabled} onUiSoundVolumeChange={setUiSoundVolume} onWindowModeChange={setWindowMode} onExitBehaviorChange={setExitBehavior} onPlayerPathChange={setPlayerPath} onPlayerArgsChange={setPlayerArgs} onTmdbApiKeyChange={setTmdbApiKey} onClearTmdbApiKey={clearTmdbApiKey} onBangumiTokenChange={setBangumiToken} onMetadataLanguageChange={setMetadataLanguage} onUiLanguageChange={setUiLanguage} onChooseDirectories={chooseDirectoriesAndScan} onRescanAll={rescanAllSources} onChoosePlayer={choosePlayerExecutable} onSavePlayer={savePlayerSettings} onSaveMetadata={saveMetadataSettings} onOpenManagement={() => transitionToScreen("management")} onRefreshCacheInfo={() => void refreshCacheInfo()} onOpenCacheDirectory={() => void openCacheDirectory()} onClearArtworkCache={() => void clearArtworkCache()} />}
          {screen === "detail" && detailItem ? <DetailView item={detailItem} files={detailFiles} selectedFile={selectedDetailFile} fileWatchStates={fileWatchStates} relatedSeasons={relatedSeasons} backgroundAssets={backgroundAssets} selectedBackgroundPath={selectedBackgroundPath} metadataCandidates={metadataCandidates} metadataStatus={metadataStatus} metadataSearchTargetId={metadataSearchTargetId} language={uiLanguage} titleSuffixContext={titleSuffixContext} onSelectFile={(file) => setSelectedFilePath(file.path)} onSwitchSeason={(season) => openDetail(season)} onSelectBackground={selectDetailBackground} onSearchMetadata={searchMetadataForItem} onApplyCandidate={applyDetailCandidate} onIgnoreCandidate={ignoreDetailCandidate} onCacheArtwork={cacheArtwork} onToggleFavorite={toggleFavorite} onSetWatchState={setWatchStateForItem} onPlay={playSelected} onClose={closeDetail} /> : null}
        </div>
      </div>
      {transientNotice ? <div className="transientNotice" role="status" aria-live="polite">{transientNotice}</div> : null}
      {exitPromptVisible ? <ExitPrompt language={uiLanguage} remember={rememberExitChoice} onRememberChange={setRememberExitChoice} onMinimize={() => void chooseExitPrompt(true)} onExit={() => void chooseExitPrompt(false)} onCancel={() => setExitPromptVisible(false)} /> : null}
      <LibraryBuildOverlay state={libraryBuild} language={uiLanguage} onMinimize={minimizeLibraryBuild} onRestore={restoreLibraryBuild} onStop={stopLibraryBuild} onResume={resumeLibraryBuild} onEnterLibrary={enterLibraryAfterInitialScan} onClose={closeLibraryBuild} />
    </main>
  );
}

function buildLibraryBuildSteps(language: UiLanguage): LibraryBuildStep[] {
  return [
    { id: "scan", label: uiLabel(language, "扫描本地文件", "Scan local files"), status: "pending", detail: "", completed: 0, total: 0 },
    { id: "local", label: uiLabel(language, "建立本地媒体库", "Build local library"), status: "pending", detail: "", completed: 0, total: 0 },
    { id: "queue", label: uiLabel(language, "准备联网补全任务", "Prepare metadata tasks"), status: "pending", detail: "", completed: 0, total: 0 },
    { id: "metadata", label: uiLabel(language, "后台补全资料", "Complete metadata"), status: "pending", detail: "", completed: 0, total: 0 },
  ];
}

function updateLibraryBuildStep(steps: LibraryBuildStep[], id: LibraryBuildStep["id"], patch: Partial<LibraryBuildStep>) {
  return steps.map((step) => step.id === id ? { ...step, ...patch } : step);
}

function ExitPrompt({ language, remember, onRememberChange, onMinimize, onExit, onCancel }: { language: UiLanguage; remember: boolean; onRememberChange: (value: boolean) => void; onMinimize: () => void; onExit: () => void; onCancel: () => void }) {
  return <div className="exitPromptOverlay" role="dialog" aria-modal="true" aria-labelledby="exit-prompt-title">
    <section className="exitPromptDialog">
      <button type="button" className="exitPromptClose" aria-label={uiLabel(language, "\u53d6\u6d88", "Cancel")} onClick={onCancel}>×</button>
      <h2 id="exit-prompt-title">{uiLabel(language, "\u662f\u5426\u6700\u5c0f\u5316\u5230\u6258\u76d8\u9000\u51fa\uff1f", "Minimize to tray when exiting?")}</h2>
      <label className="exitPromptRemember"><input type="checkbox" checked={remember} onChange={(event) => onRememberChange(event.target.checked)} /><span>{uiLabel(language, "\u4ee5\u540e\u4e0d\u518d\u8be2\u95ee", "Do not ask again")}</span></label>
      <div className="exitPromptActions">
        <button type="button" className="primaryButton" onClick={onMinimize}>{uiLabel(language, "\u662f", "Yes")}</button>
        <button type="button" className="secondaryButton" onClick={onExit}>{uiLabel(language, "\u5426\uff08\u76f4\u63a5\u9000\u51fa\uff09", "No (exit directly)")}</button>
      </div>
    </section>
  </div>;
}

function LibraryBuildOverlay({ state, language, onMinimize, onRestore, onStop, onResume, onEnterLibrary, onClose }: { state: LibraryBuildState; language: UiLanguage; onMinimize: () => void; onRestore: () => void; onStop: () => void; onResume: () => void; onEnterLibrary: () => void; onClose: () => void }) {
  if (!state.active) return null;
  const percent = state.total > 0 ? Math.round(Math.min(1, state.completed / state.total) * 100) : 0;
  const canClose = state.phase === "complete" || state.phase === "failed";
  const metadataStep = state.steps.find((step) => step.id === "metadata");
  const hasBackgroundMetadata = state.phase === "metadata" || state.canStop || state.canResume || metadataStep?.status === "running" || metadataStep?.status === "stopped";
  const enterLibraryLabel = hasBackgroundMetadata
    ? uiLabel(language, "\u8fdb\u5165\u5a92\u4f53\u5e93\u5e76\u540e\u53f0\u8865\u5168", "Enter library and continue in background")
    : uiLabel(language, "\u8fdb\u5165\u5a92\u4f53\u5e93", "Enter library");
  if (state.minimized) {
    return null;
  }
  return <div className="libraryBuildOverlay" role="dialog" aria-modal="true" aria-labelledby="library-build-title">
    <section className="libraryBuildDialog">
      <div className="libraryBuildHeader">
        <span className="mediaType">{uiLabel(language, "\u672c\u5730\u5efa\u5e93", "Local library build")}</span>
        <h2 id="library-build-title">{state.title}</h2>
        <p>{state.detail}</p>
      </div>
      <div className="libraryBuildProgress" aria-label={uiLabel(language, "\u5efa\u5e93\u8fdb\u5ea6", "Build progress")}>
        <span style={{ width: `${percent}%` }} />
      </div>
      <div className="libraryBuildStats">
        <strong>{state.total > 0 ? `${state.completed} / ${state.total}` : uiLabel(language, "\u6b63\u5728\u51c6\u5907", "Preparing")}</strong>
        <span>{percent}%</span>
      </div>
      <ol className="libraryBuildStepList">
        {state.steps.map((step) => <li key={step.id} className={`libraryBuildStep is-${step.status}`}>
          <span className="libraryBuildStepMark">{libraryBuildStepMark(step.status)}</span>
          <div>
            <strong>{step.label}</strong>
            <small>{step.detail || libraryBuildStepStatusLabel(step.status, language)}</small>
          </div>
          {step.total > 0 ? <em>{step.completed} / {step.total}</em> : null}
        </li>)}
      </ol>
      {state.error ? <p className="inlineStatus error">{state.error}</p> : null}
      <div className="libraryBuildActions">
        {state.canStop ? <button type="button" className="secondaryButton" onClick={onStop}>{uiLabel(language, "\u6682\u505c", "Pause")}</button> : null}
        {state.canResume ? <button type="button" className="secondaryButton" onClick={onResume}>{uiLabel(language, "\u7ee7\u7eed", "Continue")}</button> : null}
        {state.canEnter ? <button type="button" className="primaryButton" onClick={onEnterLibrary}>{enterLibraryLabel}</button> : null}
        {canClose ? <button type="button" className="secondaryButton" onClick={onClose}>{uiLabel(language, "\u5173\u95ed", "Close")}</button> : null}
      </div>
    </section>
  </div>;
}

function libraryBuildStepMark(status: LibraryBuildStepStatus) {
  if (status === "done") return "\u2713";
  if (status === "failed") return "!";
  if (status === "stopped") return "\u25a0";
  if (status === "skipped") return "-";
  if (status === "running") return "\u25cf";
  return "";
}

function libraryBuildStepStatusLabel(status: LibraryBuildStepStatus, language: UiLanguage) {
  if (status === "done") return uiLabel(language, "\u5df2\u5b8c\u6210", "Done");
  if (status === "running") return uiLabel(language, "\u8fdb\u884c\u4e2d", "Running");
  if (status === "failed") return uiLabel(language, "\u5931\u8d25", "Failed");
  if (status === "stopped") return uiLabel(language, "\u5df2\u6682\u505c", "Paused");
  if (status === "skipped") return uiLabel(language, "\u5df2\u8df3\u8fc7", "Skipped");
  return uiLabel(language, "\u7b49\u5f85\u4e2d", "Pending");
}
function AppNav({ screen, summary, sourceCount, itemCount, groupedItems, metrics, isScanning, buildState, powerMenuSignal, language, onScreenChange, onPowerAction, onBuildRestore, onBuildStop, onBuildResume, onBuildClose }: { screen: Screen; summary: string; sourceCount: number; itemCount: number; groupedItems: Record<MediaKind, number>; metrics: LibraryStatusMetrics; isScanning: boolean; buildState: LibraryBuildState; powerMenuSignal: number; language: UiLanguage; onScreenChange: (screen: Screen) => void; onPowerAction: (action: PowerAction) => void; onBuildRestore: () => void; onBuildStop: () => void; onBuildResume: () => void; onBuildClose: () => void }) {
  const [openMenu, setOpenMenu] = useState<"power" | "status" | null>(null);
  const [statusPinned, setStatusPinned] = useState(false);
  const navRef = useRef<HTMLElement | null>(null);
  const statusCloseTimerRef = useRef<number | null>(null);
  const navItems: Array<{ id: Exclude<Screen, "detail" | "management" | "managementEdit">; label: string }> = [
    { id: "home", label: uiLabel(language, "\u9996\u9875", "Home") },
    { id: "library", label: uiLabel(language, "\u5a92\u4f53\u5e93", "Library") },
    { id: "settings", label: uiLabel(language, "\u8bbe\u7f6e", "Settings") },
  ];
  const activeItem = navItems.find((item) => item.id === screen) ?? navItems[0];
  const isPowerOpen = openMenu === "power";
  const isStatusOpen = openMenu === "status";
  const buildActive = buildState.active;
  const buildFinished = buildState.phase === "complete" || buildState.phase === "failed";
  const isBuildBusy = buildActive && !buildFinished;
  const buildPercent = buildState.total > 0 ? Math.round(Math.min(1, buildState.completed / buildState.total) * 100) : 0;
  const statusItems = [
    { label: uiLabel(language, "\u6765\u6e90", "Sources"), value: String(sourceCount) },
    { label: uiLabel(language, "\u6761\u76ee", "Items"), value: String(itemCount) },
    { label: uiLabel(language, "\u6587\u4ef6", "Files"), value: String(metrics.fileCount) },
    { label: uiLabel(language, "\u7535\u5f71", "Movies"), value: String(groupedItems.movie) },
    { label: uiLabel(language, "\u7535\u89c6\u5267", "Series"), value: String(groupedItems.series) },
    { label: uiLabel(language, "\u52a8\u6f2b", "Anime"), value: String(groupedItems.anime) },
    { label: uiLabel(language, "\u7ee7\u7eed", "Continue"), value: String(metrics.continueCount) },
    { label: uiLabel(language, "\u6536\u85cf", "Favorites"), value: String(metrics.favoriteCount) },
    { label: uiLabel(language, "\u5df2\u770b\u5b8c", "Watched"), value: String(metrics.watchedCount) },
  ];

  const clearStatusCloseTimer = useCallback(() => {
    if (statusCloseTimerRef.current == null) return;
    window.clearTimeout(statusCloseTimerRef.current);
    statusCloseTimerRef.current = null;
  }, []);

  const closeMenus = useCallback(() => {
    clearStatusCloseTimer();
    setStatusPinned(false);
    setOpenMenu(null);
  }, [clearStatusCloseTimer]);

  const openStatusMenu = useCallback((pinned = false) => {
    clearStatusCloseTimer();
    setOpenMenu("status");
    if (pinned) setStatusPinned(true);
  }, [clearStatusCloseTimer]);

  const scheduleStatusClose = useCallback(() => {
    clearStatusCloseTimer();
    if (statusPinned) return;
    statusCloseTimerRef.current = window.setTimeout(() => {
      statusCloseTimerRef.current = null;
      setOpenMenu((current) => current === "status" ? null : current);
    }, 2000);
  }, [clearStatusCloseTimer, statusPinned]);

  useEffect(() => {
    closeMenus();
  }, [closeMenus, screen]);

  useEffect(() => {
    if (powerMenuSignal > 0) {
      clearStatusCloseTimer();
      setStatusPinned(false);
      setOpenMenu("power");
    }
  }, [clearStatusCloseTimer, powerMenuSignal]);

  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      if (!navRef.current || navRef.current.contains(event.target as Node)) return;
      closeMenus();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (openMenu) {
        event.preventDefault();
        event.stopPropagation();
        closeMenus();
      } else if (screen === "home") {
        event.preventDefault();
        event.stopPropagation();
        clearStatusCloseTimer();
        setStatusPinned(false);
        setOpenMenu("power");
      }
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [clearStatusCloseTimer, closeMenus, openMenu, screen]);

  useEffect(() => () => clearStatusCloseTimer(), [clearStatusCloseTimer]);

  const navigate = (nextScreen: Exclude<Screen, "detail">) => {
    closeMenus();
    onScreenChange(nextScreen);
  };
  const runPower = (action: PowerAction) => {
    closeMenus();
    onPowerAction(action);
  };
  const togglePowerMenu = () => {
    clearStatusCloseTimer();
    setStatusPinned(false);
    setOpenMenu((current) => current === "power" ? null : "power");
  };
  const toggleStatusMenu = () => {
    if (isStatusOpen && statusPinned) {
      closeMenus();
      return;
    }
    openStatusMenu(true);
  };
  const restoreBuildFromStatus = () => {
    clearStatusCloseTimer();
    setStatusPinned(true);
    onBuildRestore();
  };
  const closeStatusIfLeaving = (event: ReactFocusEvent<HTMLDivElement>) => {
    if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
    scheduleStatusClose();
  };

  return <nav ref={navRef} className="appNav appNavFloating" aria-label={uiLabel(language, "\u4e3b\u5bfc\u822a", "Primary navigation")}>
    <div className="topBar psCommandBar psHomeCommandBar psFloatingCommandBar">
      <div className="appMark" aria-label="影阁 FilmLoft"><AppLogo className="appLogoNav" /><span>FilmLoft</span><strong>{activeItem.label}</strong></div>
      <div className="topActions psIconNav">{navItems.map((item) => <button key={item.id} type="button" data-ui-sound="navMove" title={item.label} aria-label={item.label} className={screen === item.id ? "navButton psNavIconButton isActive" : "navButton psNavIconButton"} onClick={() => navigate(item.id)}><NavIcon id={item.id} /><span>{item.label}</span></button>)}</div>
      <div className={isPowerOpen ? "powerMenu isOpen" : "powerMenu"}>
        <button type="button" className="powerMenuTrigger" aria-label={uiLabel(language, "\u7535\u6e90\u83dc\u5355", "Power menu")} aria-expanded={isPowerOpen} aria-controls="power-menu-panel" onClick={togglePowerMenu}><PowerIcon /><span>{uiLabel(language, "\u7535\u6e90", "Power")}</span></button>
        <div id="power-menu-panel" className="powerMenuPanel" aria-hidden={!isPowerOpen}>
          <button type="button" tabIndex={isPowerOpen ? 0 : -1} data-ui-sound="back" onClick={() => runPower("exit")}>{uiLabel(language, "\u9000\u51fa", "Exit")}</button>
          <button type="button" tabIndex={isPowerOpen ? 0 : -1} data-ui-sound="confirm" onClick={() => runPower("sleep")}>{uiLabel(language, "\u4f11\u7720", "Sleep")}</button>
          <button type="button" tabIndex={isPowerOpen ? 0 : -1} data-ui-sound="deny" onClick={() => runPower("shutdown")}>{uiLabel(language, "\u5173\u95ed\u7535\u6e90", "Power off")}</button>
        </div>
      </div>
      <div className={isStatusOpen ? "navStatusMenu isOpen" : "navStatusMenu"} onMouseEnter={() => openStatusMenu(false)} onMouseLeave={scheduleStatusClose} onFocus={() => openStatusMenu(false)} onBlur={closeStatusIfLeaving}>
        <button type="button" className="navStatusTrigger" aria-label={uiLabel(language, "\u5a92\u4f53\u5e93\u72b6\u6001", "Library status")} aria-expanded={isStatusOpen} aria-controls="nav-status-panel" onClick={toggleStatusMenu}><span className={isScanning || isBuildBusy ? "statusDot isBusy" : "statusDot"} aria-hidden="true" /><NavIcon id="status" /><span>{uiLabel(language, "\u72b6\u6001", "Status")}</span></button>
        <div id="nav-status-panel" className="navStatusPanel" role="status" aria-hidden={!isStatusOpen}>
          <div className="navStatusHeader"><strong>{uiLabel(language, "\u5a92\u4f53\u5e93", "Library")}</strong><span>{isBuildBusy ? uiLabel(language, "\u540e\u53f0\u8865\u5168", "Completing") : isScanning ? uiLabel(language, "\u626b\u63cf\u4e2d", "Scanning") : uiLabel(language, "\u5c31\u7eea", "Ready")}</span></div>
          <div className="navStatusGrid">{statusItems.map((item) => <span key={item.label}><strong>{item.value}</strong><small>{item.label}</small></span>)}</div>
          {buildActive ? <section className="navBuildStatus" aria-label={uiLabel(language, "\u540e\u53f0\u5efa\u5e93\u72b6\u6001", "Background build status")}>
            <div className="navBuildStatusText"><strong>{buildState.title}</strong><span>{buildState.total > 0 ? `${buildState.completed}/${buildState.total} · ${buildPercent}%` : uiLabel(language, "\u8fdb\u884c\u4e2d", "Working")}</span></div>
            <div className="navBuildProgress"><span style={{ width: `${buildPercent}%` }} /></div>
            <p>{buildState.detail}</p>
            <div className="navStatusActions">
              <button type="button" className="linkButton" onClick={restoreBuildFromStatus}>{uiLabel(language, "\u5c55\u5f00", "Open")}</button>
              {buildState.canStop ? <button type="button" className="linkButton" onClick={onBuildStop}>{uiLabel(language, "\u6682\u505c", "Pause")}</button> : null}
              {buildState.canResume ? <button type="button" className="linkButton" onClick={onBuildResume}>{uiLabel(language, "\u7ee7\u7eed", "Continue")}</button> : null}
              {buildFinished ? <button type="button" className="linkButton" onClick={onBuildClose}>{uiLabel(language, "\u5173\u95ed", "Close")}</button> : null}
            </div>
          </section> : null}
          <p>{summary}</p>
        </div>
      </div>
    </div>
  </nav>;
}

function PowerIcon() {
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3v9" /><path d="M7.1 6.5a7 7 0 1 0 9.8 0" /></svg>;
}

function NavIcon({ id }: { id: Exclude<Screen, "detail"> | "status" | "back" | "chevronLeft" | "chevronRight" }) {
  if (id === "library") return <svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="5" width="6" height="14" rx="1.5" /><rect x="14" y="5" width="6" height="14" rx="1.5" /><path d="M7 8h.01M17 8h.01M7 16h.01M17 16h.01" /></svg>;
  if (id === "settings") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h10" /><path d="M18 7h2" /><path d="M4 17h2" /><path d="M10 17h10" /><circle cx="16" cy="7" r="2" /><circle cx="8" cy="17" r="2" /></svg>;
  if (id === "status") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 18h16" /><path d="M6 15V9" /><path d="M12 15V5" /><path d="M18 15v-3" /></svg>;
  if (id === "back") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M19 12H6" /><path d="m12 6-6 6 6 6" /></svg>;
  if (id === "chevronLeft") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m15 18-6-6 6-6" /></svg>;
  if (id === "chevronRight") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>;
  return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 11.5 12 5l8 6.5V20a1 1 0 0 1-1 1h-5v-6h-4v6H5a1 1 0 0 1-1-1v-8.5Z" /></svg>;
}

function LaunchIntro({ mode }: { mode: "first" | "normal" }) {
  return <div className={`launchIntro launchIntro-${mode}`} aria-hidden="true">
    <div className="launchIntroMark">
      <AppLogo className="launchIntroLogo" />
      <div className="launchIntroBrand">
        <strong>影阁</strong>
        <span>FilmLoft</span>
      </div>
    </div>
  </div>;
}

function AppLogo({ className = "" }: { className?: string }) {
  return <img className={["appLogo", className].filter(Boolean).join(" ")} src="/app-icon.png" alt="" aria-hidden="true" draggable={false} />;
}

function AppBrandLockup({ className = "", logoClassName = "" }: { className?: string; logoClassName?: string }) {
  return <div className={["appBrandLockup", className].filter(Boolean).join(" ")} aria-label="影阁 FilmLoft">
    <AppLogo className={logoClassName} />
    <div className="appBrandTitle" aria-hidden="true"><span className="appBrandTitleCn">影阁</span><span className="appBrandTitleEn">FilmLoft</span></div>
  </div>;
}

function Onboarding({ isScanning, status, language, readyToEnter = false, itemCount = 0, onChooseDirectories, onEnterLibrary }: { isScanning: boolean; status: string; language: UiLanguage; readyToEnter?: boolean; itemCount?: number; onChooseDirectories: () => void; onEnterLibrary?: () => void }) {
  const title = readyToEnter ? uiLabel(language, "\u672c\u5730\u5a92\u4f53\u5e93\u5df2\u5c31\u7eea", "Local media library is ready") : uiLabel(language, "\u5148\u5efa\u7acb\u4f60\u7684\u672c\u5730\u5f71\u89c6\u5e93", "Build your local media library first");
  const description = readyToEnter
    ? uiLabel(language, `\u5df2\u5efa\u7acb ${itemCount} \u4e2a\u5a92\u4f53\u6761\u76ee\u3002\u70b9\u51fb\u8fdb\u5165\u540e\u518d\u5f00\u59cb\u6d4f\u89c8\uff0c\u540e\u53f0\u8d44\u6599\u4f1a\u7ee7\u7eed\u8865\u5168\u3002`, `${itemCount} media items are ready. Enter when you want to browse; background metadata can continue.`)
    : uiLabel(language, "\u8f6f\u4ef6\u53ea\u8bfb\u626b\u63cf\u4f60\u9009\u62e9\u7684\u76ee\u5f55\uff0c\u4f18\u5148\u4f7f\u7528\u672c\u5730\u6d77\u62a5\u3001\u80cc\u666f\u56fe\u548c NFO\u3002\u8054\u7f51\u8bc6\u522b\u4f1a\u81ea\u52a8\u5e94\u7528\u6700\u4f73\u5339\u914d\uff0c\u4e0d\u4f1a\u6539\u52a8\u4f60\u7684\u5a92\u4f53\u6587\u4ef6\u3002", "The app scans selected folders read-only, prefers local posters, backdrops, and NFO files, and can automatically apply the best online metadata match.");
  return <section className="onboarding"><div className="onboardingCopy"><AppBrandLockup className="onboardingBrand" logoClassName="appLogoOnboarding" /><h2>{title}</h2><p>{description}</p><div className="guideSteps"><span>{uiLabel(language, "1. \u6dfb\u52a0\u4e00\u4e2a\u6216\u591a\u4e2a\u7535\u5f71\u3001\u5267\u96c6\u3001\u52a8\u6f2b\u6839\u76ee\u5f55", "1. Add one or more movie, series, or anime folders")}</span><span>{uiLabel(language, "2. \u8bbe\u7f6e\u5916\u90e8\u64ad\u653e\u5668\uff0c\u9ed8\u8ba4\u4f18\u5148 PotPlayer", "2. Set an external player, with PotPlayer preferred by default")}</span><span>{uiLabel(language, "3. \u5728\u8bbe\u7f6e\u91cc\u7684\u5a92\u4f53\u7ba1\u7406\u4e2d\u4fee\u6b63\u8bc6\u522b\u7ed3\u679c\u6216\u5408\u5e76\u62c6\u5206\u6761\u76ee", "3. Correct matches, merge, or split items in media management")}</span></div><div className="heroActions">{readyToEnter ? <button type="button" className="primaryButton" onClick={onEnterLibrary}>{uiLabel(language, "\u8fdb\u5165\u5a92\u4f53\u5e93", "Enter library")}</button> : <button type="button" className="primaryButton" disabled={isScanning} onClick={onChooseDirectories}>{uiLabel(language, "\u6dfb\u52a0\u76ee\u5f55\u5e76\u626b\u63cf", "Add folder and scan")}</button>}{readyToEnter ? <button type="button" className="secondaryButton psGlassButton" disabled={isScanning} onClick={onChooseDirectories}>{uiLabel(language, "\u91cd\u65b0\u9009\u62e9\u76ee\u5f55", "Choose folders again")}</button> : null}<StatusLine isScanning={isScanning} status={status} language={language} /></div></div></section>;
}

function HomeView({ selectedItem, focusedItem, items, allItems, personalSections, groupedItems, titleSuffixContext, activeFilterId, isScanning, language, selectedItemIndex, getRailScrollPosition, onRailScrollPositionChange, onSelect, onOpen, onPlay, onFilterChange }: { selectedItem?: MediaItem; focusedItem?: MediaItem; items: MediaItem[]; allItems: MediaItem[]; personalSections: PersonalSections; groupedItems: Record<MediaKind, number>; titleSuffixContext: TitleSuffixContext; activeFilterId: HomeFilterId; isScanning: boolean; language: UiLanguage; selectedItemIndex: number; getRailScrollPosition: (filterId: HomeFilterId) => number; onRailScrollPositionChange: (filterId: HomeFilterId, scrollLeft: number) => void; onSelect: (item: MediaItem | undefined, options?: HomeSelectOptions) => void; onOpen: (item: MediaItem) => void; onPlay: (item: MediaItem) => void; onFilterChange: (filter: HomeFilterId) => void }) {
  const dockTrackRef = useRef<HTMLDivElement | null>(null);
  const dragStateRef = useRef({ active: false, pointerId: -1, startX: 0, scrollLeft: 0, moved: false });
  const suppressClickUntilRef = useRef(0);
  const suppressHoverSelectUntilRef = useRef(0);
  const suppressPointerFocusUntilRef = useRef(0);
  const pendingSmoothCenterRef = useRef(false);
  const pendingCenterItemIdRef = useRef<number | null>(null);
  const handledCenterItemIdRef = useRef<number | null>(null);
  const centerRequestTokenRef = useRef(0);
  const openReadyRef = useRef<{ itemId: number | null; readyAt: number }>({ itemId: null, readyAt: 0 });
  const lastCardClickRef = useRef<{ itemId: number | null; at: number }>({ itemId: null, at: 0 });
  const lastCardOpenRef = useRef<{ itemId: number | null; at: number }>({ itemId: null, at: 0 });
  const visibleStart = Math.max(0, selectedItemIndex - HOME_DOCK_RENDER_RADIUS);
  const visibleEnd = Math.min(items.length, selectedItemIndex + HOME_DOCK_RENDER_RADIUS + 1);
  const visibleItems = useMemo(() => items.slice(visibleStart, visibleEnd), [items, visibleStart, visibleEnd]);
  const leftSpacerWidth = visibleStart > 0 ? Math.max(0, visibleStart * HOME_DOCK_ITEM_PITCH - 30) : 0;
  const hiddenRightCount = Math.max(0, items.length - visibleEnd);
  const rightSpacerWidth = hiddenRightCount > 0 ? Math.max(0, hiddenRightCount * HOME_DOCK_ITEM_PITCH + 760) : 760;
  const heroMetaText = selectedItem
    ? [selectedItem.year, formatRuntime(selectedItem.durationMs, language), selectedItem.genres, selectedItem.countries, displayRating(selectedItem, language)].filter(Boolean).join(" / ")
    : uiLabel(language, "\u9009\u62e9\u5a92\u4f53\u76ee\u5f55\u540e\uff0c\u8fd9\u91cc\u4f1a\u53d8\u6210\u4f60\u7684\u672c\u5730\u5f71\u9662\u3002", "Add a media folder to turn this into your local cinema.");
  const filters: Array<{ id: HomeFilterId; label: string; count: number }> = [
    { id: "all", label: uiLabel(language, "\u5a92\u4f53", "Media"), count: allItems.length },
    { id: "continue", label: uiLabel(language, "\u7ee7\u7eed\u89c2\u770b", "Continue"), count: buildHomeRailItems(allItems, personalSections, "continue").length },
    { id: "movie", label: uiLabel(language, "\u7535\u5f71", "Movies"), count: groupedItems.movie },
    { id: "series", label: uiLabel(language, "\u7535\u89c6\u5267", "Series"), count: groupedItems.series },
    { id: "anime", label: uiLabel(language, "\u52a8\u6f2b", "Anime"), count: groupedItems.anime },
    { id: "favorites", label: uiLabel(language, "\u6536\u85cf", "Favorites"), count: allItems.filter((item) => item.isFavorite).length || personalSections.favorites.length },
    { id: "highRated", label: uiLabel(language, "\u9ad8\u5206", "Top rated"), count: allItems.filter((item) => (item.rating ?? 0) >= 8).length || personalSections.highRated.length },
    { id: "unknown", label: uiLabel(language, "\u5f85\u786e\u8ba4", "Pending"), count: groupedItems.unknown },
  ];
  const activeFilter = filters.find((filter) => filter.id === activeFilterId) ?? filters[0];
  const handleTrackPointerDown = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    const track = event.currentTarget;
    suppressHoverSelectUntilRef.current = Date.now() + 900;
    dragStateRef.current = { active: true, pointerId: event.pointerId, startX: event.clientX, scrollLeft: track.scrollLeft, moved: false };
  }, []);

  const finishTrackPointer = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    const track = event.currentTarget;
    if (!dragStateRef.current.active || dragStateRef.current.pointerId !== event.pointerId) return;
    const moved = dragStateRef.current.moved;
    if (moved) {
      suppressClickUntilRef.current = Date.now() + 280;
      const trackRect = track.getBoundingClientRect();
      const trackCenter = trackRect.left + trackRect.width / 2;
      const nearestCard = Array.from(track.querySelectorAll<HTMLElement>(".psCoverCard"))
        .filter((card) => {
          const rect = card.getBoundingClientRect();
          return rect.right > trackRect.left && rect.left < trackRect.right;
        })
        .sort((a, b) => {
          const aRect = a.getBoundingClientRect();
          const bRect = b.getBoundingClientRect();
          return Math.abs(aRect.left + aRect.width / 2 - trackCenter) - Math.abs(bRect.left + bRect.width / 2 - trackCenter);
        })[0];
      const itemId = nearestCard ? Number(nearestCard.dataset.itemId) : NaN;
      const item = Number.isFinite(itemId) ? items.find((entry) => entry.id === itemId) : undefined;
      if (item) onSelect(item, { center: false, userInitiated: true });
    }
    dragStateRef.current.active = false;
    dragStateRef.current.moved = false;
    track.classList.remove("isDragging");
    if (track.hasPointerCapture?.(event.pointerId)) track.releasePointerCapture(event.pointerId);
  }, [items, onSelect]);

  const handleTrackPointerMove = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    const track = event.currentTarget;
    const drag = dragStateRef.current;
    if (drag.active && drag.pointerId === event.pointerId) {
      const delta = event.clientX - drag.startX;
      const dragThreshold = 14;
      if (Math.abs(delta) <= dragThreshold) return;
      if (!drag.moved) {
        drag.moved = true;
        track.classList.add("isDragging");
        track.setPointerCapture?.(event.pointerId);
      }
      track.scrollLeft = drag.scrollLeft - (delta - Math.sign(delta) * dragThreshold);
      return;
    }

  }, []);

  const handleTrackWheel = useCallback((event: ReactWheelEvent<HTMLDivElement>) => {
    const track = dockTrackRef.current;
    if (!track || (!event.shiftKey && Math.abs(event.deltaX) < Math.abs(event.deltaY))) return;
    const delta = Math.abs(event.deltaX) >= Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
    if (Math.abs(delta) < 10) return;
    event.preventDefault();
    track.scrollBy({ left: delta * 0.22, behavior: "auto" });
  }, []);

  const centerDockAtItemId = useCallback((itemId: number, behavior: ScrollBehavior) => {
    const track = dockTrackRef.current;
    if (!track) return;
    const requestToken = ++centerRequestTokenRef.current;
    const run = (remaining: number) => window.requestAnimationFrame(() => {
      if (requestToken !== centerRequestTokenRef.current) return;
      const card = track.querySelector<HTMLElement>(`[data-item-id="${itemId}"]`);
      if (card) {
        const trackRect = track.getBoundingClientRect();
        const cardRect = card.getBoundingClientRect();
        const delta = cardRect.left - trackRect.left + cardRect.width / 2 - track.clientWidth / 2;
        const maxScroll = Math.max(0, track.scrollWidth - track.clientWidth);
        const target = Math.max(0, Math.min(track.scrollLeft + delta, maxScroll));
        track.scrollTo({ left: target, behavior });
        return;
      }
      if (remaining > 0) window.setTimeout(() => run(remaining - 1), 70);
    });
    run(2);
  }, []);

  const isDockItemCentered = useCallback((itemId: number) => {
    const track = dockTrackRef.current;
    const card = track?.querySelector<HTMLElement>(`[data-item-id="${itemId}"]`);
    if (!track || !card) return false;
    const trackRect = track.getBoundingClientRect();
    const cardRect = card.getBoundingClientRect();
    const cardCenter = cardRect.left + cardRect.width / 2;
    const trackCenter = trackRect.left + trackRect.width / 2;
    return Math.abs(cardCenter - trackCenter) <= 10;
  }, []);

  const dockScrollDeltaForItem = useCallback((itemId: number) => {
    const track = dockTrackRef.current;
    const card = track?.querySelector<HTMLElement>(`[data-item-id="${itemId}"]`);
    if (!track || !card) return 0;
    const trackRect = track.getBoundingClientRect();
    const cardRect = card.getBoundingClientRect();
    const delta = cardRect.left - trackRect.left + cardRect.width / 2 - track.clientWidth / 2;
    const maxScroll = Math.max(0, track.scrollWidth - track.clientWidth);
    const target = Math.max(0, Math.min(track.scrollLeft + delta, maxScroll));
    return target - track.scrollLeft;
  }, []);

  const markCardOpenReady = useCallback((itemId: number, delayMs: number) => {
    openReadyRef.current = {
      itemId,
      readyAt: Date.now() + delayMs,
    };
  }, []);

  const openDockCard = useCallback((item: MediaItem) => {
    const now = Date.now();
    const lastOpen = lastCardOpenRef.current;
    if (lastOpen.itemId === item.id && now - lastOpen.at < 500) return;
    lastCardOpenRef.current = { itemId: item.id, at: now };
    onOpen(item);
  }, [onOpen]);

  const handleCardPointerDown = useCallback((event: ReactPointerEvent<HTMLButtonElement>) => {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    suppressPointerFocusUntilRef.current = Date.now() + 450;
    pendingSmoothCenterRef.current = true;
  }, []);

  const selectAndCenterCard = useCallback((item: MediaItem, behavior: ScrollBehavior) => {
    const alreadyCentered = item.id === focusedItem?.id && isDockItemCentered(item.id);
    const needsScroll = Math.abs(dockScrollDeltaForItem(item.id)) > 3;
    const now = Date.now();
    pendingSmoothCenterRef.current = behavior === "smooth";
    pendingCenterItemIdRef.current = item.id;
    onSelect(item, { center: true, userInitiated: true });
    handledCenterItemIdRef.current = item.id;
    centerDockAtItemId(item.id, behavior);
    const currentReady = openReadyRef.current;
    if (!needsScroll && currentReady.itemId === item.id && currentReady.readyAt > now) {
      return;
    }
    if (alreadyCentered && currentReady.itemId === item.id && now >= currentReady.readyAt) {
      markCardOpenReady(item.id, 0);
    } else {
      markCardOpenReady(item.id, needsScroll ? HOME_DOCK_SMOOTH_CENTER_SETTLE_MS + HOME_DOCK_DOUBLE_OPEN_GRACE_MS : HOME_DOCK_DOUBLE_OPEN_GRACE_MS);
    }
  }, [centerDockAtItemId, dockScrollDeltaForItem, focusedItem?.id, isDockItemCentered, markCardOpenReady, onSelect]);

  const handleCardFocus = useCallback((item: MediaItem) => {
    if (Date.now() < suppressPointerFocusUntilRef.current) return;
    selectAndCenterCard(item, "smooth");
  }, [selectAndCenterCard]);

  const handleCardClick = useCallback((event: ReactMouseEvent<HTMLButtonElement>, item: MediaItem) => {
    if (Date.now() < suppressClickUntilRef.current) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    const now = Date.now();
    const ready = openReadyRef.current;
    const lastClick = lastCardClickRef.current;
    const needsScroll = Math.abs(dockScrollDeltaForItem(item.id)) > 3;
    if (!needsScroll && ready.itemId === item.id && now >= ready.readyAt && lastClick.itemId === item.id && now - lastClick.at <= HOME_DOCK_REPEAT_OPEN_WINDOW_MS) {
      openDockCard(item);
      lastCardClickRef.current = { itemId: null, at: 0 };
      return;
    }
    lastCardClickRef.current = { itemId: item.id, at: now };
    selectAndCenterCard(item, "smooth");
  }, [dockScrollDeltaForItem, openDockCard, selectAndCenterCard]);

  const handleCardDoubleClick = useCallback((event: ReactMouseEvent<HTMLButtonElement>, item: MediaItem) => {
    const ready = openReadyRef.current;
    const needsScroll = Math.abs(dockScrollDeltaForItem(item.id)) > 3;
    const selectedOrPending = item.id === focusedItem?.id || ready.itemId === item.id;
    if (needsScroll && (ready.itemId !== item.id || Date.now() < ready.readyAt)) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (!needsScroll && !selectedOrPending) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    openDockCard(item);
  }, [dockScrollDeltaForItem, focusedItem?.id, openDockCard]);

  useLayoutEffect(() => {
    const track = dockTrackRef.current;
    if (!track) return;
    centerRequestTokenRef.current += 1;
    pendingSmoothCenterRef.current = false;
    pendingCenterItemIdRef.current = null;
    track.scrollTo({ left: getRailScrollPosition(activeFilterId), behavior: "auto" });
    return () => {
      onRailScrollPositionChange(activeFilterId, track.scrollLeft);
    };
  }, [activeFilterId, getRailScrollPosition, onRailScrollPositionChange]);

  useLayoutEffect(() => {
    const track = dockTrackRef.current;
    if (!track || !items.length || dragStateRef.current.moved) return;
    const targetItemId = pendingCenterItemIdRef.current ?? items[selectedItemIndex]?.id;
    if (!targetItemId) return;
    if (handledCenterItemIdRef.current === targetItemId) {
      pendingSmoothCenterRef.current = false;
      pendingCenterItemIdRef.current = null;
      handledCenterItemIdRef.current = null;
      return;
    }
    const frameId = window.requestAnimationFrame(() => {
      const behavior: ScrollBehavior = pendingSmoothCenterRef.current ? "smooth" : "auto";
      pendingSmoothCenterRef.current = false;
      pendingCenterItemIdRef.current = null;
      centerDockAtItemId(targetItemId, behavior);
    });
    return () => window.cancelAnimationFrame(frameId);
  }, [selectedItemIndex, activeFilterId, visibleStart, visibleEnd, items, centerDockAtItemId]);

  useEffect(() => {
    const track = dockTrackRef.current;
    if (!track) return;
    let frameId = 0;
    let timeoutId = 0;
    const centerActiveCard = () => {
      if (frameId) window.cancelAnimationFrame(frameId);
      if (timeoutId) window.clearTimeout(timeoutId);
      frameId = window.requestAnimationFrame(() => {
        frameId = 0;
        const targetItemId = items[selectedItemIndex]?.id;
        if (targetItemId) centerDockAtItemId(targetItemId, "auto");
      });
      timeoutId = window.setTimeout(() => {
        timeoutId = 0;
        const targetItemId = items[selectedItemIndex]?.id;
        if (targetItemId) centerDockAtItemId(targetItemId, "auto");
      }, 120);
    };
    const onResize = () => {
      centerActiveCard();
    };
    window.addEventListener("resize", onResize);
    return () => {
      if (frameId) window.cancelAnimationFrame(frameId);
      if (timeoutId) window.clearTimeout(timeoutId);
      window.removeEventListener("resize", onResize);
    };
  }, [selectedItemIndex, items, centerDockAtItemId]);

  return <section className="psHome psHomeV3 psHomeLean">
    <div className="psHomeCanvas psHomeStageMinimal">
      <div className="psHomeTopLeft">
        <AppBrandLockup className="homeBrandLockup" logoClassName="appLogoHomeBrand" />
        <nav className="psTopTabs" aria-label={uiLabel(language, "\u9996\u9875\u7b5b\u9009", "Home filters")}>
          {filters.map((entry) => <button type="button" key={entry.id} data-ui-sound="navMove" disabled={!entry.count} className={entry.id === activeFilterId ? "psHomeTab isActive" : "psHomeTab"} onClick={() => onFilterChange(entry.id)}>{entry.label}<span>{entry.count}</span></button>)}
        </nav>
      </div>
      <main className="psHeroMeta" aria-label={uiLabel(language, "\u5f53\u524d\u5a92\u4f53", "Current media")}>
        <div key={selectedItem?.id ?? "empty"} className="psHeroContentSwitch">
          <div className="psHeroBadges">
            <span className="mediaType">{selectedItem ? homeBadgeText(selectedItem, activeFilterId, activeFilter.label, language) : uiLabel(language, "\u672c\u5730\u5f71\u89c6\u5e93", "Local cinema")}</span>
            {items.length ? <span className="psResumeBadge">{selectedItemIndex + 1} / {items.length}</span> : null}
          </div>
          <h2 title={selectedItem ? displayMediaTitle(selectedItem, language, titleSuffixContext) : "影阁 FilmLoft"}>{selectedItem ? displayMediaTitle(selectedItem, language, titleSuffixContext) : "影阁 FilmLoft"}</h2>
          <p title={heroMetaText}>{heroMetaText}</p>
          <div className="psHomeActions">
            <button type="button" className="primaryButton psPillButton psHomePlayButton" data-ui-sound="playStart" disabled={!selectedItem} onClick={() => { if (!selectedItem) return; onSelect(selectedItem, { userInitiated: true }); onPlay(selectedItem); }}>{selectedItem ? playActionLabel(selectedItem, language) : uiLabel(language, "\u64ad\u653e", "Play")}</button>
            <button type="button" className="secondaryButton psPillButton psHomeDetailButton" disabled={!selectedItem} onClick={() => { if (!selectedItem) return; onSelect(selectedItem, { userInitiated: true }); onOpen(selectedItem); }}>{uiLabel(language, "\u67e5\u770b\u8be6\u60c5", "Details")}</button>
            {isScanning ? <span className="psHomeScanPill">{uiLabel(language, "\u626b\u63cf\u4e2d", "Scanning")}</span> : null}
          </div>
        </div>
      </main>
    </div>
    <div className="psDockShell psDockLean">
      <div className="psRailTitle"><span>{activeFilter.label}</span><strong>{items.length ? `${selectedItemIndex + 1} / ${items.length}` : "0 / 0"}</strong></div>
      <div
        ref={dockTrackRef}
        className="psCoverTrack psDockTrack psDockViewport"
        onPointerDown={handleTrackPointerDown}
        onPointerMove={handleTrackPointerMove}
        onPointerUp={finishTrackPointer}
        onPointerCancel={finishTrackPointer}
        onWheel={handleTrackWheel}
      >
        <div className="psDockTrackInner">
          {items.length ? <>
            {leftSpacerWidth > 0 ? <span className="psDockSpacer" style={{ width: leftSpacerWidth }} /> : null}
            {visibleItems.map((item) => <button type="button" key={item.id} data-item-id={item.id} data-ui-sound="mediaSelect" className={item.id === focusedItem?.id ? "psCoverCard isActive" : "psCoverCard"} onPointerDown={handleCardPointerDown} onFocus={() => handleCardFocus(item)} onClick={(event) => handleCardClick(event, item)} onDoubleClick={(event) => handleCardDoubleClick(event, item)}>
            <span className="psCoverLiftLayer">
              <span className={item.posterPath ? "psCoverArt hasCoverImage" : "psCoverArt"} style={item.posterPath ? { "--cover-url": `url("${toAssetUrl(item.posterPath)}")` } as CSSProperties : undefined}>{!item.posterPath ? <CategoryIcon kind={item.mediaType} /> : null}<span className="psCoverKindBadge">{kindLabel(item.mediaType, language)}</span></span>
              <strong title={displayMediaTitle(item, language, titleSuffixContext)}>{displayMediaTitle(item, language, titleSuffixContext)}</strong>
            </span>
          </button>)}
            {rightSpacerWidth > 0 ? <span className="psDockSpacer" style={{ width: rightSpacerWidth }} /> : null}
          </> : <div className="emptyState psEmptyState">{uiLabel(language, "\u8fd9\u4e2a\u7b5b\u9009\u4e0b\u8fd8\u6ca1\u6709\u5a92\u4f53\u3002", "No media in this filter yet.")}</div>}
        </div>
      </div>
    </div>
    <span className="keyboardHint psKeyboardHint">{uiLabel(language, "\u2190/\u2192 \u5207\u6362\u5a92\u4f53 / \u5355\u51fb\u9009\u4e2d / \u67e5\u770b\u8be6\u60c5\u6253\u5f00\u9875\u9762", "Left/Right media / click to select / Details opens the page")}</span>
  </section>;
}function CategoryIcon({ kind }: { kind: MediaKind | "favorite" | "rating" }) {
  if (kind === "series") return <svg viewBox="0 0 24 24" aria-hidden="true"><rect x="4" y="6" width="16" height="11" rx="2" /><path d="M9 20h6" /><path d="M12 17v3" /></svg>;
  if (kind === "anime") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3l2.7 5.6 6.1.9-4.4 4.3 1 6.1L12 17l-5.4 2.9 1-6.1-4.4-4.3 6.1-.9L12 3z" /></svg>;
  if (kind === "favorite") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 20s-7-4.2-8.6-8.4C2.1 8.1 4.4 5 7.7 5c1.8 0 3.2 1 4.3 2.3C13.1 6 14.5 5 16.3 5c3.3 0 5.6 3.1 4.3 6.6C19 15.8 12 20 12 20z" /></svg>;
  if (kind === "rating") return <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 19h14" /><path d="M7 16l3.8-9 3 6 2.2-4 1.5 7" /></svg>;
  if (kind === "unknown") return <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8" /><path d="M9.8 9a2.4 2.4 0 014.3 1.5c0 1.9-2.1 2-2.1 3.5" /><path d="M12 17h.01" /></svg>;
  return <svg viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="5" width="14" height="14" rx="2" /><path d="M8 5v14" /><path d="M16 5v14" /><path d="M5 9h14" /><path d="M5 15h14" /></svg>;
}

function LibraryView({ items, filter, filters, facets, query, sort, status, language, titleSuffixContext, onFilterChange, onQueryChange, onSortChange, onOpen }: { items: MediaItem[]; filter: LibraryFilter; filters: LibraryFilter[]; facets: ReturnType<typeof buildFacets>; query: string; sort: string; status: string; language: UiLanguage; titleSuffixContext: TitleSuffixContext; onFilterChange: (filter: LibraryFilter) => void; onQueryChange: (value: string) => void; onSortChange: (value: string) => void; onOpen: (item: MediaItem) => void }) {
  return <section className="browseSurface psLibraryClean"><div className="browseHeader"><div><h2>{uiLabel(language, "\u5a92\u4f53\u5e93", "Library")}</h2><p>{status}</p></div><div className="browseSearch"><input value={query} onChange={(event) => onQueryChange(event.target.value)} placeholder={uiLabel(language, "\u641c\u7d22\u6807\u9898\u3001\u539f\u540d\u3001\u6587\u4ef6\u540d", "Search title, original title, or file name")} /><select value={sort} onChange={(event) => onSortChange(event.target.value)}><option value="recent">{uiLabel(language, "\u6700\u8fd1\u6dfb\u52a0", "Recently added")}</option><option value="year">{uiLabel(language, "\u5e74\u4efd", "Year")}</option><option value="rating">{uiLabel(language, "\u8bc4\u5206", "Rating")}</option><option value="played">{uiLabel(language, "\u6700\u8fd1\u64ad\u653e", "Recently played")}</option></select></div></div><div className="filterRows psFilterPanel"><div className="filterChipRow psFilterBar">{filters.map((entry) => <button type="button" key={entry.id} className={filter.id === entry.id ? "filterChip psFilterChip isActive" : "filterChip psFilterChip"} onClick={() => onFilterChange(entry)}>{libraryFilterLabel(entry, language)}</button>)}</div><FacetLine label={uiLabel(language, "\u7c7b\u578b", "Genre")} values={facets.genres} onPick={(genre) => onFilterChange({ id: "genre:" + genre, label: genre, genre })} /><FacetLine label={uiLabel(language, "\u5730\u533a", "Region")} values={facets.countries} onPick={(country) => onFilterChange({ id: "country:" + country, label: country, country })} /><FacetLine label={uiLabel(language, "\u5e74\u4efd", "Year")} values={facets.years.map(String)} onPick={(year) => onFilterChange({ id: "year:" + year, label: year, year: Number(year) })} /></div><section className="resultsPanel psLibraryResults"><div className="sectionHeader"><h3>{uiLabel(language, "\u6761\u76ee", "Items")}</h3><span>{uiLabel(language, items.length + " \u4e2a", items.length + " items")}</span></div><div className="resultGrid">{items.length ? items.map((item) => <LibraryCard key={item.id} item={item} language={language} titleSuffixContext={titleSuffixContext} onOpen={() => onOpen(item)} />) : <div className="emptyState compact">{uiLabel(language, "\u6ca1\u6709\u7b26\u5408\u6761\u4ef6\u7684\u6761\u76ee\u3002", "No items match these filters.")}</div>}</div></section></section>;
}

function FacetLine({ label, values, onPick }: { label: string; values: string[]; onPick: (value: string) => void }) {
  if (!values.length) return null;
  return <div className="facetLine psFacetLine"><span>{label}</span>{values.slice(0, 12).map((value) => <button type="button" key={value} className="filterChip psFilterChip" onClick={() => onPick(value)}>{value}</button>)}</div>;
}


function ManagementView({ items, status, filter, query, selectedIds, isManaging, mergeTargetId, titleSuffixContext, onBack, onFilterChange, onQueryChange, onToggleSelection, onSelectAll, onClearSelection, onBatchIdentify, onBatchAccept, onIgnoreCandidates, onMarkType, onApplyCandidate, onEdit, onRestoreArtwork, onMergeTargetChange, onMerge, onSplit, onIgnoreFile }: { items: ManagementItem[]; status: string; filter: string; query: string; selectedIds: Set<number>; isManaging: boolean; mergeTargetId: string; titleSuffixContext: TitleSuffixContext; onBack: () => void; onFilterChange: (value: string) => void; onQueryChange: (value: string) => void; onToggleSelection: (id: number) => void; onSelectAll: () => void; onClearSelection: () => void; onBatchIdentify: () => void; onBatchAccept: () => void; onIgnoreCandidates: () => void; onMarkType: (kind: MediaKind) => void; onApplyCandidate: (candidate: MetadataCandidate) => void; onEdit: (item: MediaItem) => void; onRestoreArtwork: (itemId: number, kind: "poster" | "backdrop") => void; onMergeTargetChange: (value: string) => void; onMerge: () => void; onSplit: (entry: ManagementItem) => void; onIgnoreFile: (entry: ManagementItem) => void }) {
  const managementTabs = [
    { id: "pending", label: "待确认" },
    { id: "all", label: "全部" },
    { id: "unmatched", label: "未匹配" },
    { id: "accepted", label: "已应用" },
    { id: "ignored", label: "已忽略" },
  ];
  return <section className="managementSurface">
    <div className="managementHeader">
      <div><button type="button" className="subpageBackButton isIconOnly" data-ui-sound="back" aria-label="返回设置" title="返回" onClick={onBack}><NavIcon id="back" /></button><span className="mediaType">Management</span><h2>{"\u5a92\u4f53\u7ba1\u7406\u4e2d\u5fc3"}</h2><p>{status}</p></div>
      <div className="managementSearch"><input value={query} onChange={(event) => onQueryChange(event.target.value)} placeholder={"\u641c\u7d22\u6761\u76ee"} /></div>
    </div>
    <div className="managementTabs" role="tablist" aria-label="媒体管理分区">
      {managementTabs.map((entry) => <button type="button" key={entry.id} role="tab" aria-selected={filter === entry.id} className={filter === entry.id ? "managementTab isActive" : "managementTab"} onClick={() => onFilterChange(entry.id)}>{entry.label}</button>)}
    </div>
    <div className="managementToolbar"><button type="button" className="secondaryButton" onClick={onSelectAll}>{"\u5168\u9009"}</button><button type="button" className="secondaryButton" onClick={onClearSelection}>{"\u6e05\u7a7a"}</button><button type="button" className="primaryButton" disabled={isManaging} onClick={onBatchIdentify}>{"\u6279\u91cf\u8bc6\u522b"}</button><button type="button" className="secondaryButton" disabled={isManaging} onClick={onBatchAccept}>{"\u63a5\u53d7\u63a8\u8350"}</button><button type="button" className="secondaryButton" disabled={isManaging} onClick={onIgnoreCandidates}>{"\u5ffd\u7565\u5019\u9009"}</button><select className="compactSelect" onChange={(event) => event.target.value && onMarkType(event.target.value as MediaKind)} defaultValue=""><option value="">{"\u6279\u91cf\u6539\u7c7b\u578b"}</option><option value="movie">{"\u7535\u5f71"}</option><option value="series">{"\u7535\u89c6\u5267"}</option><option value="anime">{"\u52a8\u6f2b"}</option><option value="unknown">{"\u5f85\u786e\u8ba4"}</option></select><span>{"\u5df2\u9009 " + selectedIds.size + " \u4e2a"}</span></div>
    <div className="managementModeNotice" role="status"><strong>{"\u5217\u8868\u6a21\u5f0f"}</strong><span>{status}</span></div>
    <div className="managementGrid"><div className="managementList">{items.length ? items.map((entry) => <ManagementRow key={entry.item.id} entry={entry} selected={selectedIds.has(entry.item.id)} titleSuffixContext={titleSuffixContext} onToggle={() => onToggleSelection(entry.item.id)} onApplyCandidate={onApplyCandidate} onEdit={() => onEdit(entry.item)} onRestoreArtwork={onRestoreArtwork} onSplit={() => onSplit(entry)} onIgnoreFile={() => onIgnoreFile(entry)} />) : <div className="emptyState compact">{"\u6682\u65e0\u9700\u8981\u7ba1\u7406\u7684\u6761\u76ee\u3002"}</div>}</div><aside className="managementSide"><section className="managementPanel"><h3>{"\u5408\u5e76\u6761\u76ee"}</h3><p>{"\u9009\u62e9\u6e90\u6761\u76ee\uff0c\u8f93\u5165\u76ee\u6807\u6761\u76ee ID \u540e\u5408\u5e76\u3002\u4ec5\u4fee\u6539\u5e94\u7528\u6570\u636e\u5e93\uff0c\u4e0d\u79fb\u52a8\u771f\u5b9e\u6587\u4ef6\u3002"}</p><div className="playerInputRow"><input value={mergeTargetId} onChange={(event) => onMergeTargetChange(event.target.value)} placeholder={"\u76ee\u6807\u6761\u76ee ID"} /><button type="button" className="settingsAction settingsActionSecondary" onClick={onMerge}>{"\u5408\u5e76"}</button></div></section><section className="managementPanel"><h3>{"\u624b\u52a8\u4fee\u6b63"}</h3><p>{"\u70b9\u51fb\u6761\u76ee\u7684\u7f16\u8f91\uff0c\u4f1a\u8fdb\u5165\u72ec\u7acb\u7f16\u8f91\u9875\u9762\u3002"}</p></section></aside></div>
  </section>;
}

function ManagementEditPage({ item, titleSuffixContext, onBack, onSave, onChooseImage }: { item: MediaItem; titleSuffixContext: TitleSuffixContext; onBack: () => void; onSave: (draft: ManualEditDraft) => void; onChooseImage: () => Promise<string | null> }) {
  return <section className="managementSurface managementEditSurface">
    <div className="managementHeader">
      <div><button type="button" className="subpageBackButton isIconOnly" data-ui-sound="back" aria-label="返回媒体管理" title="返回" onClick={onBack}><NavIcon id="back" /></button><span className="mediaType">Edit</span><h2>{displayMediaTitle(item, "zh-CN", titleSuffixContext)}</h2><p>{"编辑本地媒体资料和图片选择。"}</p></div>
    </div>
    <div className="managementEditLayout">
      <aside className="managementEditPreview">
        <div className="managementEditBackdrop" style={item.backdropPath ? { backgroundImage: "url(\"" + toAssetUrl(item.backdropPath) + "\")" } : undefined} />
        <div className="managementEditPoster" style={item.posterPath ? { backgroundImage: "url(\"" + toAssetUrl(item.posterPath) + "\")" } : undefined}>{!item.posterPath ? <CategoryIcon kind={item.mediaType} /> : null}</div>
        <strong>{displayMediaTitle(item, "zh-CN", titleSuffixContext)}</strong>
        <small>{[kindLabel(item.mediaType), item.year, item.fileCount + " 文件"].filter(Boolean).join(" / ")}</small>
      </aside>
      <ManualEditPanel item={item} titleSuffixContext={titleSuffixContext} onSave={onSave} onCancel={onBack} onChooseImage={onChooseImage} />
    </div>
  </section>;
}

function ManagementRow({ entry, selected, titleSuffixContext, onToggle, onApplyCandidate, onEdit, onRestoreArtwork, onSplit, onIgnoreFile }: { entry: ManagementItem; selected: boolean; titleSuffixContext: TitleSuffixContext; onToggle: () => void; onApplyCandidate: (candidate: MetadataCandidate) => void; onEdit: () => void; onRestoreArtwork: (itemId: number, kind: "poster" | "backdrop") => void; onSplit: () => void; onIgnoreFile: () => void }) {
  const item = entry.item;
  const candidate = entry.bestCandidate;
  const posterStyle = item.posterPath ? { backgroundImage: "url(\"" + toAssetUrl(item.posterPath) + "\")" } : undefined;
  return <article className={selected ? "managementRow isSelected" : "managementRow"}><label className="checkCell"><input type="checkbox" checked={selected} onChange={onToggle} /><span>{item.id}</span></label><div className="managementPoster" style={posterStyle}><span>{kindLabel(item.mediaType)}</span></div><div className="managementMain"><div className="managementTitle"><strong>{displayMediaTitle(item, "zh-CN", titleSuffixContext)}</strong><small>{[item.year, item.genres, item.countries, item.fileCount + " " + "\u6587\u4ef6"].filter(Boolean).join(" / ")}</small></div>{candidate ? <div className="recommendedCandidate"><span>{providerLabel(candidate.provider)} / {Math.round(candidate.confidence * 100)}%</span><strong>{candidate.title}</strong><small>{[candidate.year, candidate.genres, candidate.countries].filter(Boolean).join(" / ")}</small></div> : <p className="inlineStatus">{"\u6682\u65e0\u5019\u9009\uff0c\u53ef\u5148\u6279\u91cf\u8bc6\u522b\u3002"}</p>}<small className="pathHint">{entry.sampleFilePath || "\u6682\u65e0\u6587\u4ef6"}</small></div><div className="managementActions"><button type="button" className="linkButton" disabled={!candidate?.id} onClick={() => candidate && onApplyCandidate(candidate)}>{"\u5e94\u7528\u5019\u9009"}</button><button type="button" className="linkButton" onClick={onEdit}>{"\u7f16\u8f91"}</button><button type="button" className="linkButton" onClick={() => onRestoreArtwork(item.id, "poster")}>{"\u6062\u590d\u5c01\u9762"}</button><button type="button" className="linkButton" onClick={() => onRestoreArtwork(item.id, "backdrop")}>{"\u6062\u590d\u80cc\u666f"}</button><button type="button" className="linkButton" disabled={!entry.sampleFilePath} onClick={onSplit}>{"\u62c6\u51fa\u6587\u4ef6"}</button><button type="button" className="linkButton" disabled={!entry.sampleFilePath} onClick={onIgnoreFile}>{"\u5ffd\u7565\u6587\u4ef6"}</button></div></article>;
}

function ManualEditPanel({ item, titleSuffixContext, onSave, onCancel, onChooseImage }: { item: MediaItem; titleSuffixContext: TitleSuffixContext; onSave: (draft: ManualEditDraft) => void; onCancel: () => void; onChooseImage: () => Promise<string | null> }) {
  const [draft, setDraft] = useState<ManualEditDraft>(() => itemToDraft(item));
  useEffect(() => setDraft(itemToDraft(item)), [item]);
  const update = (field: keyof ManualEditDraft, value: string) => setDraft((current) => ({ ...current, [field]: value }));
  return <div className="managementPanel editPanel"><h3>{"\u7f16\u8f91\uff1a" + displayMediaTitle(item, "zh-CN", titleSuffixContext)}</h3><label className="fieldLabel">{"\u7c7b\u578b"}</label><select className="wideInput" value={draft.mediaType} onChange={(event) => update("mediaType", event.target.value)}><option value="movie">{"\u7535\u5f71"}</option><option value="series">{"\u7535\u89c6\u5267"}</option><option value="anime">{"\u52a8\u6f2b"}</option><option value="unknown">{"\u5f85\u786e\u8ba4"}</option></select><label className="fieldLabel">{"\u6807\u9898"}</label><input className="wideInput" value={draft.title} onChange={(event) => update("title", event.target.value)} /><label className="fieldLabel">{"\u539f\u540d"}</label><input className="wideInput" value={draft.originalTitle} onChange={(event) => update("originalTitle", event.target.value)} /><div className="twoFields"><label><span>{"\u5e74\u4efd"}</span><input className="wideInput" value={draft.year} onChange={(event) => update("year", event.target.value)} /></label><label><span>{"\u8bc4\u5206"}</span><input className="wideInput" value={draft.rating} onChange={(event) => update("rating", event.target.value)} /></label></div><label className="fieldLabel">{"\u7b80\u4ecb"}</label><textarea value={draft.overview} onChange={(event) => update("overview", event.target.value)} /><label className="fieldLabel">{"\u7c7b\u578b / \u56fd\u5bb6\u5730\u533a"}</label><div className="twoFields"><input className="wideInput" value={draft.genres} onChange={(event) => update("genres", event.target.value)} placeholder={"\u79d1\u5e7b,\u60ac\u7591"} /><input className="wideInput" value={draft.countries} onChange={(event) => update("countries", event.target.value)} placeholder={"\u4e2d\u56fd,\u65e5\u672c"} /></div><label className="fieldLabel">{"\u6d77\u62a5 / \u80cc\u666f"}</label><div className="playerInputRow"><input value={draft.posterPath} onChange={(event) => update("posterPath", event.target.value)} placeholder={"\u6d77\u62a5\u8def\u5f84\u6216 URL"} /><button type="button" className="settingsAction settingsActionSecondary" onClick={async () => { const value = await onChooseImage(); if (value) update("posterPath", value); }}>{"\u9009\u62e9"}</button></div><div className="playerInputRow"><input value={draft.backdropPath} onChange={(event) => update("backdropPath", event.target.value)} placeholder={"\u80cc\u666f\u8def\u5f84\u6216 URL"} /><button type="button" className="settingsAction settingsActionSecondary" onClick={async () => { const value = await onChooseImage(); if (value) update("backdropPath", value); }}>{"\u9009\u62e9"}</button></div><div className="panelActions"><button type="button" className="primaryButton" onClick={() => onSave(draft)}>{"\u4fdd\u5b58\u7f16\u8f91"}</button><button type="button" className="secondaryButton" onClick={onCancel}>{"\u53d6\u6d88"}</button></div></div>;
}

function SettingsView({ mediaSources, players, playerPath, playerArgs, tmdbApiKey, bangumiToken, metadataLanguage, uiLanguage, windowMode, exitBehavior, metadataRuntime, cacheInfo, cacheStatus, isScanning, status, uiSoundEnabled, uiSoundVolume, onUiSoundEnabledChange, onUiSoundVolumeChange, onWindowModeChange, onExitBehaviorChange, onPlayerPathChange, onPlayerArgsChange, onTmdbApiKeyChange, onClearTmdbApiKey, onBangumiTokenChange, onMetadataLanguageChange, onUiLanguageChange, onChooseDirectories, onRescanAll, onChoosePlayer, onSavePlayer, onSaveMetadata, onOpenManagement, onRefreshCacheInfo, onOpenCacheDirectory, onClearArtworkCache }: { mediaSources: MediaSource[]; players: PlayerCandidate[]; playerPath: string; playerArgs: string; tmdbApiKey: string; bangumiToken: string; metadataLanguage: string; uiLanguage: UiLanguage; windowMode: WindowMode; exitBehavior: ExitBehavior; metadataRuntime: MetadataRuntimeConfig | null; cacheInfo: CacheInfo | null; cacheStatus: string; isScanning: boolean; status: string; uiSoundEnabled: boolean; uiSoundVolume: number; onUiSoundEnabledChange: (value: boolean) => void; onUiSoundVolumeChange: (value: number) => void; onWindowModeChange: (value: WindowMode) => void; onExitBehaviorChange: (value: ExitBehavior) => void; onPlayerPathChange: (value: string) => void; onPlayerArgsChange: (value: string) => void; onTmdbApiKeyChange: (value: string) => void; onClearTmdbApiKey: () => void; onBangumiTokenChange: (value: string) => void; onMetadataLanguageChange: (value: string) => void; onUiLanguageChange: (value: UiLanguage) => void; onChooseDirectories: () => void; onRescanAll: () => void; onChoosePlayer: () => void; onSavePlayer: () => void; onSaveMetadata: () => void; onOpenManagement: () => void; onRefreshCacheInfo: () => void; onOpenCacheDirectory: () => void; onClearArtworkCache: () => void }) {
  const normalizedPlayerPath = normalizePlayerPath(playerPath);
  const displayPlayers = useMemo(() => buildPlayerChoices(players, normalizedPlayerPath), [players, normalizedPlayerPath]);
  const volumeStyle = { "--volumePercent": `${Math.round(Math.max(0, Math.min(1, uiSoundVolume)) * 100)}%` } as CSSProperties;
  const hasManualTmdbKey = Boolean(tmdbApiKey.trim());
  const manualTmdbLooksLikeToken = looksLikeReadAccessToken(tmdbApiKey);
  const tmdbReady = Boolean(metadataRuntime?.metadataProxyAvailable || metadataRuntime?.defaultTmdbAvailable || hasManualTmdbKey);
  const tmdbDefaultLabel = tmdbReady ? uiLabel(uiLanguage, "\u8054\u7f51\u8bc6\u522b\u5df2\u5c31\u7eea", "Online matching ready") : uiLabel(uiLanguage, "TMDB \u672a\u914d\u7f6e", "TMDB not configured");
  const tmdbStatusHint = manualTmdbLooksLikeToken
    ? uiLabel(uiLanguage, "\u5df2\u68c0\u6d4b\u5230\u8bfb\u8bbf\u95ee\u4ee4\u724c\uff0c\u8bf7\u6e05\u9664\u6216\u6539\u586b API \u5bc6\u94a5\u3002", "A read access token was detected. Clear it or enter an API key.")
    : tmdbReady
      ? uiLabel(uiLanguage, "\u4f1a\u81ea\u52a8\u8865\u5168\u6d77\u62a5\u3001\u6a2a\u56fe\u3001\u7b80\u4ecb\u548c\u7247\u957f\u3002", "Posters, backdrops, summaries, and runtimes will be filled automatically.")
      : uiLabel(uiLanguage, "\u586b\u5165 TMDB API Key \u540e\u53ef\u542f\u7528\u81ea\u52a8\u8bc6\u522b\u3002", "Add a TMDB API key to enable automatic matching.");

  return <section className="settingsSurface psSettingsSurface">
    <div className="settingsHeader"><div className="settingsTitleBlock"><AppLogo className="appLogoSettings" /><div><h2>{uiLabel(uiLanguage, "\u8bbe\u7f6e", "Settings")}</h2></div></div><StatusLine isScanning={isScanning} status={status} language={uiLanguage} /></div>
    <div className="settingsGrid psSettingsGrid">
      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u754c\u9762", "Interface")}</div>
      <section className="settingsPanel psSettingsPanel">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u754c\u9762\u8bed\u8a00", "Interface language")}</h3><span>{uiLanguage === "en-US" ? "English" : "\u7b80\u4f53\u4e2d\u6587"}</span></div>
        <p>{uiLabel(uiLanguage, "\u754c\u9762\u8bed\u8a00\u548c\u5143\u6570\u636e\u8bed\u8a00\u5206\u5f00\u8bbe\u7f6e\uff1a\u8fd9\u91cc\u63a7\u5236\u8f6f\u4ef6\u6309\u94ae\u3001\u5bfc\u822a\u548c\u4e3b\u8981\u6d4f\u89c8\u754c\u9762\u3002", "Interface language is separate from metadata language. This controls app navigation, buttons, and the main browsing experience.")}</p>
        <label className="fieldLabel" htmlFor="uiLanguage">{uiLabel(uiLanguage, "\u754c\u9762\u8bed\u8a00", "Interface language")}</label>
        <div id="uiLanguage" className="settingsSegmented" role="group" aria-label={uiLabel(uiLanguage, "\u754c\u9762\u8bed\u8a00", "Interface language")}><button type="button" className={uiLanguage === "zh-CN" ? "settingsSegment isActive" : "settingsSegment"} onClick={() => onUiLanguageChange("zh-CN")}>{"\u7b80\u4f53\u4e2d\u6587"}</button><button type="button" className={uiLanguage === "en-US" ? "settingsSegment isActive" : "settingsSegment"} onClick={() => onUiLanguageChange("en-US")}>English</button></div>
      </section>

      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u5a92\u4f53", "Media")}</div>
      <section className="settingsPanel psSettingsPanel">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u5a92\u4f53\u76ee\u5f55", "Media folders")}</h3><span>{uiLabel(uiLanguage, mediaSources.length + " \u4e2a\u6765\u6e90", mediaSources.length + " sources")}</span></div>
        <p>{uiLabel(uiLanguage, "\u8fd9\u91cc\u96c6\u4e2d\u7ba1\u7406\u626b\u63cf\u8def\u5f84\uff0c\u9996\u9875\u53ea\u4fdd\u7559\u6c89\u6d78\u6d4f\u89c8\u3002", "Manage scanned folders here so the home screen stays focused on browsing.")}</p>
        <div className="sourceList">{mediaSources.length ? mediaSources.map((source) => <article key={source.id} className="sourceRow"><strong>{source.name}</strong><span>{source.path}</span></article>) : <div className="emptyState compact">{uiLabel(uiLanguage, "\u8fd8\u6ca1\u6709\u5a92\u4f53\u76ee\u5f55\u3002", "No media folders yet.")}</div>}</div>
        <div className="panelActions"><button type="button" className="settingsAction settingsActionPrimary" onClick={onChooseDirectories}>{uiLabel(uiLanguage, "\u6dfb\u52a0\u5e76\u626b\u63cf", "Add and scan")}</button><button type="button" className="settingsAction settingsActionSecondary" disabled={!mediaSources.length || isScanning} onClick={onRescanAll}>{uiLabel(uiLanguage, "\u91cd\u65b0\u626b\u63cf", "Rescan")}</button></div>
      </section>

      <section className="settingsPanel psSettingsPanel settingsManagementCard">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u5a92\u4f53\u7ba1\u7406", "Media management")}</h3><span>{uiLabel(uiLanguage, "\u8bc6\u522b / \u4fee\u6b63", "Match / Fix")}</span></div>
        <p>{uiLabel(uiLanguage, "\u6279\u91cf\u8bc6\u522b\u3001\u4fee\u6b63\u5339\u914d\u3001\u5408\u5e76\u6216\u62c6\u5206\u6761\u76ee\u90fd\u653e\u5728\u8fd9\u91cc\uff0c\u4e3b\u5bfc\u822a\u4fdd\u6301\u7b80\u6d01\u3002", "Batch matching, correcting matches, merging, and splitting items live here.")}</p>
        <div className="panelActions"><button type="button" className="settingsAction settingsActionPrimary" onClick={onOpenManagement}>{uiLabel(uiLanguage, "\u6253\u5f00\u5a92\u4f53\u7ba1\u7406", "Open media management")}</button></div>
      </section>

      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u7f13\u5b58", "Cache")}</div>
      <section className="settingsPanel psSettingsPanel settingsCacheCard">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u672c\u5730\u7f13\u5b58", "Local cache")}</h3><span>{cacheInfo ? formatBytes(cacheInfo.databaseBytes + cacheInfo.artworkBytes) : uiLabel(uiLanguage, "\u8bfb\u53d6\u4e2d", "Loading")}</span></div>
        <p>{uiLabel(uiLanguage, "\u5143\u6570\u636e\u6570\u636e\u5e93\u548c\u6d77\u62a5\u3001\u6a2a\u56fe\u7f13\u5b58\u4fdd\u5b58\u5728 AppData\uff0c\u4e0d\u4f1a\u5199\u5165\u5a92\u4f53\u76ee\u5f55\u3002", "The metadata database, posters, and backdrops are stored in AppData. Media folders are not modified.")}</p>
        <div className="cacheInfoGrid">
          <span><small>{uiLabel(uiLanguage, "\u6570\u636e\u5e93", "Database")}</small><strong>{cacheInfo ? formatBytes(cacheInfo.databaseBytes) : "-"}</strong></span>
          <span><small>{uiLabel(uiLanguage, "\u56fe\u7247\u7f13\u5b58", "Artwork cache")}</small><strong>{cacheInfo ? formatBytes(cacheInfo.artworkBytes) : "-"}</strong></span>
          <span><small>{uiLabel(uiLanguage, "\u56fe\u7247\u6587\u4ef6", "Artwork files")}</small><strong>{cacheInfo ? String(cacheInfo.artworkFiles) : "-"}</strong></span>
        </div>
        <div className="cachePathBlock"><small>AppData</small><span>{cacheInfo?.appDataDir ?? "C:\\Users\\...\\AppData\\Roaming\\com.localcinema.library"}</span></div>
        {cacheStatus ? <p className="inlineStatus">{cacheStatus}</p> : null}
        <div className="panelActions"><button type="button" className="settingsAction settingsActionPrimary" onClick={onOpenCacheDirectory}>{uiLabel(uiLanguage, "\u6253\u5f00\u7f13\u5b58\u76ee\u5f55", "Open cache folder")}</button><button type="button" className="settingsAction settingsActionSecondary" onClick={onRefreshCacheInfo}>{uiLabel(uiLanguage, "\u5237\u65b0\u4fe1\u606f", "Refresh info")}</button><button type="button" className="settingsAction settingsActionSecondary" onClick={onClearArtworkCache}>{uiLabel(uiLanguage, "\u6e05\u7406\u56fe\u7247\u7f13\u5b58", "Clear artwork cache")}</button></div>
      </section>

      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u64ad\u653e", "Playback")}</div>
      <section className="settingsPanel psSettingsPanel">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u64ad\u653e\u5668", "Player")}</h3><span>{displayPlayers.find((player) => normalizePlayerPath(player.path) === normalizedPlayerPath)?.label ?? uiLabel(uiLanguage, "\u5c1a\u672a\u9009\u62e9", "Not selected")}</span></div>
        <label className="fieldLabel" htmlFor="playerPath">{uiLabel(uiLanguage, "\u64ad\u653e\u5668\u8def\u5f84", "Player path")}</label>
        <div className="playerInputRow"><input id="playerPath" value={playerPath} onChange={(event) => onPlayerPathChange(event.target.value)} placeholder="C:\\Program Files\\DAUM\\PotPlayer\\PotPlayerMini64.exe" /><button type="button" className="settingsAction settingsActionSecondary" onClick={onChoosePlayer}>{uiLabel(uiLanguage, "\u9009\u62e9", "Choose")}</button></div>
        <label className="fieldLabel" htmlFor="playerArgs">{uiLabel(uiLanguage, "\u542f\u52a8\u53c2\u6570\u6a21\u677f", "Launch arguments")}</label>
        <input id="playerArgs" className="wideInput" value={playerArgs} onChange={(event) => onPlayerArgsChange(event.target.value)} placeholder={"{file} /fullscreen"} />
        <div className="playerCandidates">{displayPlayers.map((player) => {
          const selected = Boolean(player.path) && normalizePlayerPath(player.path) === normalizedPlayerPath;
          const className = ["candidate", player.exists ? "isFound" : "isMissing", selected ? "isSelected" : ""].filter(Boolean).join(" ");
          return <article key={player.id} className={className}>
            <button type="button" className="candidateMain" disabled={!player.exists} onClick={() => player.exists && onPlayerPathChange(player.path)} title={player.path || player.statusLabel}>
              <span>{player.label}</span>
              <small>{selected ? uiLabel(uiLanguage, "\u5f53\u524d", "Current") : playerStatusLabel(player, uiLanguage)}</small>
            </button>
            {player.exists ? <span className="candidatePath">{player.path}</span> : <button type="button" className="candidateDownload" onClick={() => window.open(player.downloadUrl, "_blank")}>{uiLabel(uiLanguage, "\u4e0b\u8f7d", "Download")}</button>}
          </article>;
        })}</div>
        <div className="panelActions"><button type="button" className="settingsAction settingsActionPrimary" onClick={onSavePlayer}>{uiLabel(uiLanguage, "\u4fdd\u5b58\u64ad\u653e\u5668", "Save player")}</button></div>
      </section>

      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u7a97\u53e3", "Window")}</div>
      <section className="settingsPanel psSettingsPanel settingsWindowCard">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u7a97\u53e3\u6a21\u5f0f", "Window mode")}</h3><span>{windowModeLabel(windowMode, uiLanguage)}</span></div>
        <p>{uiLabel(uiLanguage, "\u9ed8\u8ba4\u5168\u5c4f\u6253\u5f00\uff1b\u9700\u8981\u8fb9\u64ad\u8fb9\u64cd\u4f5c\u65f6\u53ef\u5207\u5230\u7a97\u53e3\u5316\u6216\u65e0\u8fb9\u6846\u5168\u5c4f\u3002", "The app opens fullscreen by default. Switch to windowed or borderless when you want to multitask.")}</p>
        <div className="settingsSegmented settingsWindowMode" role="group" aria-label={uiLabel(uiLanguage, "\u7a97\u53e3\u6a21\u5f0f", "Window mode")}>
          {(["fullscreen", "windowed", "borderless"] as WindowMode[]).map((mode) => <button type="button" key={mode} className={windowMode === mode ? "settingsSegment isActive" : "settingsSegment"} onClick={() => onWindowModeChange(mode)}>{windowModeLabel(mode, uiLanguage)}</button>)}
        </div>
        <label className="fieldLabel">{uiLabel(uiLanguage, "\u9000\u51fa\u884c\u4e3a", "Exit behavior")}</label>
        <div className="settingsSegmented settingsExitBehavior" role="group" aria-label={uiLabel(uiLanguage, "\u9000\u51fa\u884c\u4e3a", "Exit behavior")}>
          {(["ask", "tray", "exit"] as ExitBehavior[]).map((mode) => <button type="button" key={mode} className={exitBehavior === mode ? "settingsSegment isActive" : "settingsSegment"} onClick={() => onExitBehaviorChange(mode)}>{exitBehaviorLabel(mode, uiLanguage)}</button>)}
        </div>
      </section>

      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u8054\u7f51\u8bc6\u522b", "Online matching")}</div>
      <section className="settingsPanel psSettingsPanel metadataSettings">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u8054\u7f51\u5143\u6570\u636e", "Online metadata")}</h3><span>TMDB / Bangumi</span></div>
        <p>{uiLabel(uiLanguage, "\u9ed8\u8ba4\u4f18\u5148\u4f7f\u7528\u672c\u5730\u56fe\u7247\u548c NFO\uff1b\u8054\u7f51\u8bc6\u522b\u4f1a\u81ea\u52a8\u5e94\u7528\u6700\u4f73\u5339\u914d\u5e76\u7f13\u5b58\u6d77\u62a5\u548c\u6a2a\u56fe\u3002", "Local artwork and NFO are preferred. Online matching auto-applies the best match and caches posters and backdrops.")}</p>
        <div className="metadataNotice"><strong>{tmdbDefaultLabel}</strong><span>{tmdbStatusHint}</span></div>
        <details className="metadataAdvanced"><summary>{uiLabel(uiLanguage, "\u9ad8\u7ea7 API \u914d\u7f6e", "Advanced API settings")}</summary><label className="fieldLabel" htmlFor="tmdbApiKey">TMDB API Key</label><div className="playerInputRow"><input id="tmdbApiKey" className="wideInput" type="password" value={tmdbApiKey} onChange={(event) => onTmdbApiKeyChange(event.target.value)} placeholder={uiLabel(uiLanguage, "\u53ef\u9009", "Optional")} /><button type="button" className="settingsAction settingsActionSecondary" disabled={!tmdbApiKey.trim()} onClick={onClearTmdbApiKey}>{uiLabel(uiLanguage, "\u6e05\u9664", "Clear")}</button></div><label className="fieldLabel" htmlFor="bangumiToken">Bangumi Token</label><input id="bangumiToken" className="wideInput" type="password" value={bangumiToken} onChange={(event) => onBangumiTokenChange(event.target.value)} placeholder={uiLabel(uiLanguage, "\u53ef\u9009", "Optional")} /></details>
        <label className="fieldLabel" htmlFor="metadataLanguage">{uiLabel(uiLanguage, "\u9996\u9009\u8bed\u8a00", "Preferred language")}</label><select id="metadataLanguage" className="wideInput" value={metadataLanguage} onChange={(event) => onMetadataLanguageChange(event.target.value)}><option value="zh-CN">{"\u7b80\u4f53\u4e2d\u6587 zh-CN"}</option><option value="zh-TW">{"\u7e41\u4f53\u4e2d\u6587 zh-TW"}</option><option value="en-US">English en-US</option></select>
        <div className="panelActions"><button type="button" className="settingsAction settingsActionPrimary" onClick={onSaveMetadata}>{uiLabel(uiLanguage, "\u4fdd\u5b58\u5143\u6570\u636e\u914d\u7f6e", "Save metadata settings")}</button></div>
      </section>

      <div className="settingsGroupLabel">{uiLabel(uiLanguage, "\u53cd\u9988", "Feedback")}</div>
      <section className="settingsPanel psSettingsPanel psSoundPanel">
        <div className="panelHeader"><h3>{uiLabel(uiLanguage, "\u754c\u9762\u53cd\u9988", "Interface feedback")}</h3><span>{uiSoundEnabled ? uiLabel(uiLanguage, "\u97f3\u6548\u5f00\u542f", "Sound on") : uiLabel(uiLanguage, "\u97f3\u6548\u5173\u95ed", "Sound off")}</span></div>
        <p>{uiLabel(uiLanguage, "\u7126\u70b9\u79fb\u52a8\u3001\u786e\u8ba4\u548c\u8fd4\u56de\u4f1a\u6709\u77ed\u4fc3\u63d0\u793a\u97f3\u3002", "Focus, confirm, and back actions use short UI sounds.")}</p>
        <label className="soundToggle"><input type="checkbox" checked={uiSoundEnabled} onChange={(event) => onUiSoundEnabledChange(event.target.checked)} /><span>{uiLabel(uiLanguage, "\u542f\u7528 UI \u97f3\u6548", "Enable UI sounds")}</span></label>
        <label className="fieldLabel" htmlFor="uiSoundVolume">{uiLabel(uiLanguage, "\u97f3\u91cf", "Volume")}</label>
        <div className="volumeRow"><input id="uiSoundVolume" className="settingsRange" style={volumeStyle} type="range" min="0" max="1" step="0.05" value={uiSoundVolume} onChange={(event) => onUiSoundVolumeChange(Number(event.target.value))} /><span>{Math.round(uiSoundVolume * 100)}%</span></div>
      </section>
    </div>
  </section>;
}
function DetailView({ item, files, selectedFile, fileWatchStates, relatedSeasons, backgroundAssets, selectedBackgroundPath, metadataCandidates, metadataStatus, metadataSearchTargetId, language, titleSuffixContext, onSelectFile, onSwitchSeason, onSelectBackground, onSearchMetadata, onApplyCandidate, onIgnoreCandidate, onCacheArtwork, onToggleFavorite, onSetWatchState, onPlay, onClose }: { item: MediaItem; files: MediaFile[]; selectedFile?: MediaFile; fileWatchStates: FileWatchState[]; relatedSeasons: MediaItem[]; backgroundAssets: ArtworkAsset[]; selectedBackgroundPath: string | null; metadataCandidates: MetadataCandidate[]; metadataStatus: string; metadataSearchTargetId: number | null; language: UiLanguage; titleSuffixContext: TitleSuffixContext; onSelectFile: (file: MediaFile) => void; onSwitchSeason: (item: MediaItem) => void; onSelectBackground: (path: string) => void; onSearchMetadata: (item: MediaItem) => void; onApplyCandidate: (candidate: MetadataCandidate) => void; onIgnoreCandidate: (candidate: MetadataCandidate) => void; onCacheArtwork: (candidate: MetadataCandidate, kind: "poster" | "backdrop", urlOverride?: string) => void; onToggleFavorite: (item: MediaItem) => void; onSetWatchState: (item: MediaItem, watchState: WatchState, file?: MediaFile) => void; onPlay: () => void; onClose: () => void }) {
  const [viewerOpen, setViewerOpen] = useState(false);
  const [viewerIndex, setViewerIndex] = useState(0);
  const [seasonTransitionKey, setSeasonTransitionKey] = useState(0);
  const previousItemIdRef = useRef(item.id);
  const poster = item.posterPath || selectedFile?.posterPath;
  const fallbackWide = item.backdropPath || selectedFile?.backdropPath;
  const backdrop = selectedBackgroundPath || fallbackWide || poster;
  const backgroundChoices = useMemo(() => buildBackgroundChoices(backgroundAssets, fallbackWide ?? null, poster ?? null).filter((choice) => choice.role === "wide"), [backgroundAssets, fallbackWide, poster]);
  const selectedBackgroundIndex = selectedBackgroundPath ? backgroundChoices.findIndex((choice) => choice.path === selectedBackgroundPath) : -1;
  const selectedAsset = backgroundChoices.find((asset) => asset.path === backdrop);
  const isPosterBackdrop = Boolean(backdrop && ((!fallbackWide && backdrop === poster) || selectedAsset?.role === "poster"));
  const selectedFileState = selectedFile ? fileWatchStates.find((state) => state.mediaFilePath === selectedFile.path) : undefined;
  const playableGroups = useMemo(() => buildPlayableFileGroups(item, files, fileWatchStates, language), [item, files, fileWatchStates, language]);
  const selectedEntry = playableGroups.flatMap((group) => group.entries).find((entry) => entry.file.path === selectedFile?.path);
  const isSingleMoviePlayback = item.mediaType === "movie" && playableGroups.length === 1 && playableGroups[0]?.kind === "single" && playableGroups[0]?.entries.length === 1;
  const isSearching = metadataSearchTargetId === item.id;
  const actionableCandidates = metadataCandidates.filter((candidate) => candidate.status === "candidate");
  const showMetadataCandidates = isSearching || actionableCandidates.length > 0;
  const completionState: WatchState = item.watchState === "watched" ? "watching" : "watched";
  const completionLabel = item.watchState === "watched" ? uiLabel(language, "\u5df2\u8ffd\u5b8c", "Finished") : uiLabel(language, "\u6807\u8bb0\u770b\u5b8c", "Mark finished");
  const runtimeText = formatRuntime(item.durationMs ?? selectedFile?.durationMs ?? null, language);
  const fileSummary = playableSummary(item, playableGroups, files.length, language);
  const selectedFileSpec = selectedFile ? [selectedEntry?.detail, formatBytes(selectedFile.sizeBytes), selectedFileState ? watchStateLabel(selectedFileState.watchState, language) : null].filter(Boolean).join(" / ") : uiLabel(language, "\u6682\u65e0\u53ef\u64ad\u653e\u6587\u4ef6", "No playable file");
  const detailFacts = [
    { label: uiLabel(language, "\u7c7b\u578b", "Type"), value: kindLabel(item.mediaType, language) },
    { label: uiLabel(language, "\u5e74\u4efd", "Year"), value: item.year ? String(item.year) : "-" },
    { label: uiLabel(language, "\u7247\u957f", "Length"), value: runtimeText || "-" },
    { label: uiLabel(language, "\u8bc4\u5206", "Rating"), value: displayRating(item, language) ?? "-" },
    { label: uiLabel(language, "\u5a92\u4f53", "Media"), value: fileSummary },
    { label: uiLabel(language, "\u72b6\u6001", "Status"), value: watchStateLabel(item.watchState, language) },
  ];
  const pickBackdropImage = useCallback((nextIndex: number) => {
    if (!backgroundChoices.length) return;
    const normalized = (nextIndex + backgroundChoices.length) % backgroundChoices.length;
    setViewerIndex(normalized);
    onSelectBackground(backgroundChoices[normalized].path);
  }, [backgroundChoices, onSelectBackground]);
  useEffect(() => {
    if (!backgroundChoices.length) {
      if (viewerIndex !== 0) setViewerIndex(0);
      return;
    }
    if (viewerIndex >= backgroundChoices.length) setViewerIndex(0);
  }, [backgroundChoices, viewerIndex]);
  useEffect(() => {
    if (previousItemIdRef.current === item.id) return;
    previousItemIdRef.current = item.id;
    setViewerOpen(false);
    setSeasonTransitionKey((value) => value + 1);
  }, [item.id]);

  return <section className="detailPage psDetailPage psDetailPageWide" aria-label={item.title + " details"}>
    {backdrop ? <div className={isPosterBackdrop ? "detailBackdrop psDetailBackdrop isPosterBackdrop" : "detailBackdrop psDetailBackdrop isWideBackdrop"} style={{ backgroundImage: "url(\"" + toAssetUrl(backdrop) + "\")" }} /> : null}
    <button type="button" className="closeButton psBackButton psIconBackButton psDetailCornerBack" data-ui-sound="back" aria-label={uiLabel(language, "\u8fd4\u56de", "Back")} onClick={onClose}><NavIcon id="back" /><span>{uiLabel(language, "\u8fd4\u56de", "Back")}</span></button>
    <div key={seasonTransitionKey} className="psDetailSeasonTransition">
    <div className="psDetailStage">
      <div className="psDetailHero">
        <div className="psDetailPosterColumn">
          <div className="detailPoster psDetailPoster" style={poster ? { backgroundImage: "url(\"" + toAssetUrl(poster) + "\")" } : undefined}>{!poster ? <span>{kindLabel(item.mediaType, language)}</span> : null}</div>
          <div className="psDetailFactGrid">{detailFacts.map((fact) => <span key={fact.label}><small>{fact.label}</small><strong>{fact.value}</strong></span>)}</div>
        </div>
        <div className="detailCopy psDetailCopy">
          <span className="mediaType">{kindLabel(item.mediaType, language)} / {watchStateLabel(item.watchState, language)}</span>
          <h2>{displayMediaTitle(item, language, titleSuffixContext)}</h2>
          <p className="detailMeta">{[item.year, runtimeText, item.genres, item.countries, displayRating(item, language), item.lastPlayedAtMs ? uiLabel(language, "\u6700\u8fd1\u64ad\u653e", "Last played") + " " + formatDate(item.lastPlayedAtMs, language) : null].filter(Boolean).join(" / ") || uiLabel(language, "\u672c\u5730\u5a92\u4f53\u6761\u76ee", "Local media item")}</p>
          <p className="overview">{item.overview || uiLabel(language, "\u6682\u65e0\u7b80\u4ecb\u3002\u5339\u914d\u5f71\u7247\u4fe1\u606f\u540e\uff0c\u8fd9\u91cc\u4f1a\u81ea\u52a8\u8865\u4e0a\u3002", "No synopsis yet. Match movie info later and it will appear here.")}</p>
          <div className="psDetailInfoDeck">
            <article><span>{uiLabel(language, "\u5f53\u524d\u64ad\u653e", "Current file")}</span><strong>{selectedEntry?.label ?? uiLabel(language, "\u672a\u9009\u62e9", "Not selected")}</strong><small>{selectedFileSpec}</small></article>
            <article><span>{uiLabel(language, "\u672c\u5730\u8d44\u6599", "Local info")}</span><strong>{fileSummary}</strong><small>{[item.genres, item.countries].filter(Boolean).join(" / ") || uiLabel(language, "\u7b49\u5f85\u5339\u914d\u5b8c\u5584\u8d44\u6599", "Waiting for matched details")}</small></article>
            <article><span>{uiLabel(language, "\u64ad\u653e\u8bb0\u5f55", "Play history")}</span><strong>{watchStateLabel(item.watchState, language)}</strong><small>{item.lastPlayedAtMs ? formatDate(item.lastPlayedAtMs, language) : uiLabel(language, "\u8fd8\u6ca1\u6709\u64ad\u653e\u8bb0\u5f55", "No play history yet")}</small></article>
          </div>
          <div className="detailActions psDetailActions psDetailActionCluster">
            <button type="button" className="primaryButton psPlayButton psPrimaryAction" data-ui-sound="playStart" disabled={!selectedFile} onClick={onPlay}>{playActionLabel(item, language)}</button>
            <button type="button" data-ui-sound={item.isFavorite ? "favoriteOff" : "favoriteOn"} className={item.isFavorite ? "assetButton psGlassButton psFavoriteButton isActive" : "assetButton psGlassButton psFavoriteButton"} onClick={() => onToggleFavorite(item)}><span aria-hidden="true">{item.isFavorite ? "\u2665" : "\u2661"}</span>{item.isFavorite ? uiLabel(language, "\u5df2\u6536\u85cf", "Favorited") : uiLabel(language, "\u6536\u85cf", "Favorite")}</button>
            <button type="button" className="secondaryButton psPillButton psGlassButton psSecondaryAction" disabled={isSearching} onClick={() => onSearchMetadata(item)}>{isSearching ? uiLabel(language, "\u91cd\u8bc6\u522b\u4e2d", "Re-matching") : uiLabel(language, "\u8054\u7f51\u91cd\u8bc6\u522b", "Re-match online")}</button>
          </div>
          <div className="userAssetBar psUserAssetBar psDetailStateBar">
            <div className="ratingStrip psDetailFileSummary"><span>{displayRating(item, language) ?? uiLabel(language, "\u6682\u65e0\u5916\u90e8\u8bc4\u5206", "No external rating")}</span><small>{fileSummary}{selectedFileState ? " / " + uiLabel(language, "\u5f53\u524d", "Current") + " " + watchStateLabel(selectedFileState.watchState, language) : ""}</small></div>
            <button type="button" className={item.watchState === "watched" ? "secondaryButton psPillButton psGlassButton psCompleteButton isActive" : "secondaryButton psPillButton psGlassButton psCompleteButton"} onClick={() => onSetWatchState(item, completionState)}>{completionLabel}</button>
          </div>
        </div>
      </div>
      <div className="psDetailLowerGrid">
        <div className="detailColumns psDetailColumns psDetailPlaybackArea">
          <div className="fileList psFileList psPlayablePicker" aria-label={uiLabel(language, "\u64ad\u653e\u6587\u4ef6", "Playback files")}>
            {relatedSeasons.length > 1 ? <SeasonSwitcher seasons={relatedSeasons} currentItemId={item.id} language={language} onSwitch={onSwitchSeason} /> : null}
            {isSingleMoviePlayback && selectedEntry ? <section className="psSinglePlaybackCard"><header><span>{uiLabel(language, "\u64ad\u653e\u6587\u4ef6", "Playable file")}</span><small>{selectedFileSpec}</small></header><strong>{selectedEntry.title || displayMediaTitle(item, language, titleSuffixContext)}</strong><p>{uiLabel(language, "\u8fd9\u662f\u5f53\u524d\u5f71\u7247\u7684\u4e3b\u64ad\u653e\u6587\u4ef6\uff0c\u76f4\u63a5\u70b9\u51fb\u64ad\u653e\u5373\u53ef\u7ee7\u7eed\u3002", "This is the main playable file for this movie. Press play to continue directly.")}</p></section> : playableGroups.length ? playableGroups.map((group) => <section className={group.showHeader ? "psPlayableGroup" : "psPlayableGroup isSingle"} key={group.id}>{group.showHeader ? <header className="psPlayableGroupHeader"><span>{group.title}</span><small>{group.subtitle}</small></header> : null}<div className="psPlayableGrid">{group.entries.map((entry) => <button type="button" key={entry.file.path} data-ui-sound="mediaSelect" title={entry.accessibleLabel} className={selectedFile?.path === entry.file.path ? "fileRow psPlayableCard isSelected" : "fileRow psPlayableCard"} aria-pressed={selectedFile?.path === entry.file.path} onClick={() => onSelectFile(entry.file)} onDoubleClick={onPlay}><strong>{entry.label}</strong><span>{entry.title}</span><small>{entry.detail}</small></button>)}</div></section>) : <div className="emptyState compact">{uiLabel(language, "\u8fd9\u4e2a\u6761\u76ee\u8fd8\u6ca1\u6709\u53ef\u64ad\u653e\u6587\u4ef6\u3002", "This item has no playable files yet.")}</div>}
          </div>
        </div>
        <aside className="psDetailSideRail">
          {backgroundChoices.length ? <BackdropPreviewCarousel choices={backgroundChoices} selectedIndex={selectedBackgroundIndex >= 0 ? selectedBackgroundIndex : 0} language={language} onOpen={(index) => { setViewerIndex(index); setViewerOpen(true); }} /> : null}
          {showMetadataCandidates ? <div className="psMetadataColumn"><MetadataCandidateList candidates={actionableCandidates} status={metadataStatus} language={language} onApplyCandidate={onApplyCandidate} onIgnoreCandidate={onIgnoreCandidate} onCacheArtwork={onCacheArtwork} /></div> : null}
        </aside>
      </div>
    </div>
    </div>
    {viewerOpen && backgroundChoices.length ? <BackdropViewer choices={backgroundChoices} index={viewerIndex} language={language} onPick={pickBackdropImage} onClose={() => setViewerOpen(false)} /> : null}
  </section>;
}

function SeasonSwitcher({ seasons, currentItemId, language, onSwitch }: { seasons: MediaItem[]; currentItemId: number; language: UiLanguage; onSwitch: (item: MediaItem) => void }) {
  return <section className="psSeasonSwitcher" aria-label={uiLabel(language, "\u5207\u6362\u5b63", "Switch season")}>
    <div className="psSeasonSwitcherHeader">
      <span>{uiLabel(language, "\u5b63", "Seasons")}</span>
      <small>{seasons.length}</small>
    </div>
    <div className="psSeasonButtons">
      {seasons.map((season) => {
        const active = season.id === currentItemId;
        return <button type="button" key={season.id} className={active ? "psSeasonButton isActive" : "psSeasonButton"} disabled={active} aria-pressed={active} onClick={() => onSwitch(season)} title={seasonLabel(season, language)}>
          <span className="psSeasonButtonThumb" style={season.posterPath ? { backgroundImage: "url(\"" + toAssetUrl(season.posterPath) + "\")" } : undefined}>{!season.posterPath ? seasonLabel(season, language) : null}</span>
          <span className="psSeasonButtonText">{seasonLabel(season, language)}</span>
        </button>;
      })}
    </div>
  </section>;
}

function DetailViewLegacy({ item, files, selectedFile, fileWatchStates, backgroundAssets, selectedBackgroundPath, metadataCandidates, metadataStatus, metadataSearchTargetId, language, onSelectFile, onSelectBackground, onSearchMetadata, onApplyCandidate, onCacheArtwork, onToggleFavorite, onSetWatchState, onPlay, onClose }: { item: MediaItem; files: MediaFile[]; selectedFile?: MediaFile; fileWatchStates: FileWatchState[]; backgroundAssets: ArtworkAsset[]; selectedBackgroundPath: string | null; metadataCandidates: MetadataCandidate[]; metadataStatus: string; metadataSearchTargetId: number | null; language: UiLanguage; onSelectFile: (file: MediaFile) => void; onSelectBackground: (path: string) => void; onSearchMetadata: (item: MediaItem) => void; onApplyCandidate: (candidate: MetadataCandidate) => void; onCacheArtwork: (candidate: MetadataCandidate, kind: "poster" | "backdrop", urlOverride?: string) => void; onToggleFavorite: (item: MediaItem) => void; onSetWatchState: (item: MediaItem, watchState: WatchState, file?: MediaFile) => void; onPlay: () => void; onClose: () => void }) {
  const poster = item.posterPath || selectedFile?.posterPath;
  const fallbackWide = item.backdropPath || selectedFile?.backdropPath;
  const backdrop = selectedBackgroundPath || fallbackWide || poster;
  const selectedAsset = selectedBackgroundPath ? backgroundAssets.find((asset) => asset.path === selectedBackgroundPath) : undefined;
  const isPosterBackdrop = Boolean(backdrop && ((!fallbackWide && backdrop === poster) || selectedAsset?.role === "poster"));
  const isSearching = metadataSearchTargetId === item.id;
  const selectedFileState = selectedFile ? fileWatchStates.find((state) => state.mediaFilePath === selectedFile.path) : undefined;
  const playableGroups = useMemo(() => buildPlayableFileGroups(item, files, fileWatchStates, language), [item, files, fileWatchStates, language]);
  const fileSummary = playableSummary(item, playableGroups, files.length, language);
  const completionState: WatchState = item.watchState === "watched" ? (item.lastPlayedAtMs || selectedFileState?.lastPlayedAtMs ? "watching" : "unwatched") : "watched";
  const completionLabel = uiLabel(language, "\u5df2\u8ffd\u5b8c", "Finished");
  const playableEntries = playableGroups.flatMap((group) => group.entries);
  const selectedEntry = playableEntries.find((entry) => entry.file.path === selectedFile?.path) ?? playableEntries[0];
  const isSingleMoviePlayback = item.mediaType === "movie" && playableEntries.length <= 1;
  const runtimeText = formatRuntime(item.durationMs, language);
  const runtimeFactText = runtimeText ?? uiLabel(language, "\u5f85\u5339\u914d", "Pending");
  const fileCountLabel = item.episodeCount > 0
    ? uiLabel(language, item.episodeCount + " \u96c6", item.episodeCount + " episodes")
    : uiLabel(language, item.fileCount + " \u4e2a\u6587\u4ef6", item.fileCount + " files");
  const selectedFileSpec = selectedFile
    ? [qualityLabel(selectedFile) || selectedFile.extension.toUpperCase(), formatBytes(selectedFile.sizeBytes), selectedFileState ? watchStateLabel(selectedFileState.watchState, language) : null].filter(Boolean).join(" / ")
    : uiLabel(language, "\u6682\u65e0\u53ef\u64ad\u653e\u6587\u4ef6", "No playable file");
  const detailFacts = [
    { label: uiLabel(language, "\u7c7b\u578b", "Type"), value: kindLabel(item.mediaType, language) },
    { label: uiLabel(language, "\u5e74\u4efd", "Year"), value: item.year ? String(item.year) : "-" },
    { label: uiLabel(language, "\u7247\u957f", "Length"), value: runtimeFactText },
    { label: uiLabel(language, "\u8bc4\u5206", "Rating"), value: item.rating == null ? "-" : item.rating.toFixed(1) },
    { label: uiLabel(language, "\u5a92\u4f53", "Media"), value: fileCountLabel },
    { label: uiLabel(language, "\u72b6\u6001", "State"), value: watchStateLabel(item.watchState, language) },
  ];
  const actionableCandidates = metadataCandidates.filter((candidate) => candidate.status !== "accepted");
  const showMetadataCandidates = isSearching || actionableCandidates.length > 0;

  return <section className="detailPage psDetailPage" aria-label={item.title + " details"}>{backdrop ? <div className={isPosterBackdrop ? "detailBackdrop psDetailBackdrop isPosterBackdrop" : "detailBackdrop psDetailBackdrop isWideBackdrop"} style={{ backgroundImage: "url(\"" + toAssetUrl(backdrop) + "\")" }} /> : null}<div className="psDetailStage"><button type="button" className="closeButton psBackButton psIconBackButton" data-ui-sound="back" aria-label={uiLabel(language, "\u8fd4\u56de", "Back")} onClick={onClose}><NavIcon id="back" /><span>{uiLabel(language, "\u8fd4\u56de", "Back")}</span></button><div className="psDetailHero"><div className="psDetailPosterColumn"><div className="detailPoster psDetailPoster" style={poster ? { backgroundImage: "url(\"" + toAssetUrl(poster) + "\")" } : undefined}>{!poster ? <span>{kindLabel(item.mediaType, language)}</span> : null}</div><div className="psDetailFactGrid">{detailFacts.map((fact) => <span key={fact.label}><small>{fact.label}</small><strong>{fact.value}</strong></span>)}</div></div><div className="detailCopy psDetailCopy"><span className="mediaType">{kindLabel(item.mediaType, language)} / {watchStateLabel(item.watchState, language)}</span><h2>{displayMediaTitle(item, language)}</h2><p className="detailMeta">{[item.year, runtimeText, item.genres, item.countries, displayRating(item, language), item.lastPlayedAtMs ? uiLabel(language, "\u6700\u8fd1\u64ad\u653e", "Last played") + " " + formatDate(item.lastPlayedAtMs, language) : null].filter(Boolean).join(" / ") || uiLabel(language, "\u672c\u5730\u5a92\u4f53\u6761\u76ee", "Local media item")}</p><p className="overview">{item.overview || uiLabel(language, "\u6682\u65e0\u7b80\u4ecb\u3002\u5339\u914d\u5f71\u7247\u4fe1\u606f\u540e\uff0c\u8fd9\u91cc\u4f1a\u81ea\u52a8\u8865\u4e0a\u3002", "No synopsis yet. Match movie info later and it will appear here.")}</p><div className="psDetailInfoDeck"><article><span>{uiLabel(language, "\u5f53\u524d\u64ad\u653e", "Current file")}</span><strong>{selectedEntry?.label ?? uiLabel(language, "\u672a\u9009\u62e9", "Not selected")}</strong><small>{selectedFileSpec}</small></article><article><span>{uiLabel(language, "\u672c\u5730\u8d44\u6599", "Local info")}</span><strong>{fileSummary}</strong><small>{[item.genres, item.countries].filter(Boolean).join(" / ") || uiLabel(language, "\u7b49\u5f85\u5339\u914d\u5b8c\u5584\u8d44\u6599", "Waiting for matched details")}</small></article><article><span>{uiLabel(language, "\u64ad\u653e\u8bb0\u5f55", "Play history")}</span><strong>{watchStateLabel(item.watchState, language)}</strong><small>{item.lastPlayedAtMs ? formatDate(item.lastPlayedAtMs, language) : uiLabel(language, "\u8fd8\u6ca1\u6709\u64ad\u653e\u8bb0\u5f55", "No play history yet")}</small></article></div><div className="detailActions psDetailActions psDetailActionCluster"><button type="button" className="primaryButton psPlayButton psPrimaryAction" data-ui-sound="playStart" disabled={!selectedFile} onClick={onPlay}>{playActionLabel(item, language)}</button><button type="button" className="secondaryButton psPillButton psGlassButton psSecondaryAction" disabled={isSearching} onClick={() => onSearchMetadata(item)}>{isSearching ? uiLabel(language, "\u8bc6\u522b\u4e2d", "Matching") : uiLabel(language, "\u8054\u7f51\u8bc6\u522b", "Match metadata")}</button><button type="button" data-ui-sound={item.isFavorite ? "favoriteOff" : "favoriteOn"} className={item.isFavorite ? "assetButton psGlassButton psFavoriteButton isActive" : "assetButton psGlassButton psFavoriteButton"} onClick={() => onToggleFavorite(item)}><span aria-hidden="true">{item.isFavorite ? "\u2665" : "\u2661"}</span>{item.isFavorite ? uiLabel(language, "\u5df2\u6536\u85cf", "Favorited") : uiLabel(language, "\u6536\u85cf", "Favorite")}</button></div><div className="userAssetBar psUserAssetBar psDetailStateBar"><div className="ratingStrip psDetailFileSummary"><span>{displayRating(item, language) ?? uiLabel(language, "\u6682\u65e0\u5916\u90e8\u8bc4\u5206", "No external rating")}</span><small>{fileSummary}{selectedFileState ? " / " + uiLabel(language, "\u5f53\u524d", "Current") + " " + watchStateLabel(selectedFileState.watchState, language) : ""}</small></div><button type="button" className={item.watchState === "watched" ? "secondaryButton psPillButton psGlassButton psCompleteButton isActive" : "secondaryButton psPillButton psGlassButton psCompleteButton"} onClick={() => onSetWatchState(item, completionState)}>{completionLabel}</button></div></div></div><BackgroundAssetStrip assets={backgroundAssets} selectedPath={backdrop ?? null} fallbackWidePath={fallbackWide ?? null} fallbackPosterPath={poster ?? null} onSelect={onSelectBackground} /><div className="detailColumns psDetailColumns psDetailPlaybackArea"><div className="fileList psFileList psPlayablePicker" aria-label={uiLabel(language, "\u64ad\u653e\u6587\u4ef6", "Playback files")}>{isSingleMoviePlayback && selectedEntry ? <section className="psSinglePlaybackCard"><header><span>{uiLabel(language, "\u64ad\u653e\u6587\u4ef6", "Playable file")}</span><small>{selectedFileSpec}</small></header><strong>{selectedEntry.title || displayMediaTitle(item, language)}</strong><p>{uiLabel(language, "\u8fd9\u662f\u5f53\u524d\u5f71\u7247\u7684\u4e3b\u64ad\u653e\u6587\u4ef6\uff0c\u76f4\u63a5\u70b9\u51fb\u64ad\u653e\u5373\u53ef\u7ee7\u7eed\u3002", "This is the main playable file for this movie. Press play to continue directly.")}</p></section> : playableGroups.length ? playableGroups.map((group) => <section className={group.showHeader ? "psPlayableGroup" : "psPlayableGroup isSingle"} key={group.id}>{group.showHeader ? <header className="psPlayableGroupHeader"><span>{group.title}</span><small>{group.subtitle}</small></header> : null}<div className="psPlayableGrid">{group.entries.map((entry) => <button type="button" key={entry.file.path} data-ui-sound="mediaSelect" title={entry.accessibleLabel} className={selectedFile?.path === entry.file.path ? "fileRow psPlayableCard isSelected" : "fileRow psPlayableCard"} aria-pressed={selectedFile?.path === entry.file.path} onClick={() => onSelectFile(entry.file)} onDoubleClick={onPlay}><strong>{entry.label}</strong><span>{entry.title}</span><small>{entry.detail}</small></button>)}</div></section>) : <div className="emptyState compact">{uiLabel(language, "\u8fd9\u4e2a\u6761\u76ee\u8fd8\u6ca1\u6709\u53ef\u64ad\u653e\u6587\u4ef6\u3002", "This item has no playable files yet.")}</div>}</div>{showMetadataCandidates ? <div className="psMetadataColumn"><MetadataCandidateList candidates={actionableCandidates} status={metadataStatus} language={language} onApplyCandidate={onApplyCandidate} onCacheArtwork={onCacheArtwork} /></div> : null}</div></div></section>;
}

function MetadataCandidateList({ candidates, status, language, onApplyCandidate, onIgnoreCandidate, onCacheArtwork }: { candidates: MetadataCandidate[]; status: string; language: UiLanguage; onApplyCandidate: (candidate: MetadataCandidate) => void; onIgnoreCandidate?: (candidate: MetadataCandidate) => void; onCacheArtwork: (candidate: MetadataCandidate, kind: "poster" | "backdrop", urlOverride?: string) => void }) {
  return <section className="metadataPanel isCompact" aria-label={uiLabel(language, "\u8054\u7f51\u5143\u6570\u636e\u5019\u9009", "Metadata candidates")}>
    <div className="metadataHeader"><h3>{uiLabel(language, "可选匹配", "Match options")}</h3><span>{candidates.length}</span></div>
    <p className="metadataStatus">{status}</p>
    <div className="metadataCandidates">
      {candidates.length ? candidates.map((candidate) => {
        const poster = candidate.cachedPosterPath || candidate.posterUrl;
        const previewBackdrop = candidate.cachedBackdropPath || candidate.backdropUrl || candidate.extraBackdropUrls?.[0] || null;
        const remoteBackdrops = candidate.extraBackdropUrls ?? [];
        const posterStyle = poster ? { backgroundImage: "url(\"" + toAssetUrl(poster) + "\")" } : undefined;
        return <article key={candidate.provider + "-" + candidate.externalId} className="metadataCandidate">
          <div className="candidatePoster" style={posterStyle}><span>{providerLabel(candidate.provider)}</span></div>
          <div className="candidateBody">
            <div className="candidateTitle"><strong>{candidate.title}</strong><span className="confidencePill">{Math.round(candidate.confidence * 100)}%</span></div>
            <small>{[candidate.year, candidateRatingLabel(candidate, language), candidate.genres, candidate.countries].filter(Boolean).join(" / ") || candidate.mediaType}</small>
            <p>{candidate.overview || candidate.failureReason || uiLabel(language, "\u6682\u65e0\u7b80\u4ecb\u3002", "No overview yet.")}</p>
            {previewBackdrop ? <button type="button" className="candidateBackdropPreview" style={{ backgroundImage: "url(\"" + toAssetUrl(previewBackdrop) + "\")" }} onClick={() => onCacheArtwork(candidate, "backdrop", previewBackdrop)}><span>{uiLabel(language, "\u7f13\u5b58\u8fd9\u5f20\u6a2a\u56fe", "Cache this backdrop")}</span></button> : null}
            <div className="candidateActions">
              <button type="button" className="candidateActionButton" disabled={!candidate.id} onClick={() => onApplyCandidate(candidate)}>{uiLabel(language, "\u5e94\u7528", "Apply")}</button>
              <button type="button" className="candidateActionButton" disabled={!candidate.id || !onIgnoreCandidate} onClick={() => onIgnoreCandidate?.(candidate)}>{uiLabel(language, "\u5ffd\u7565", "Ignore")}</button>
              <button type="button" className="candidateActionButton" disabled={!candidate.posterUrl} onClick={() => onCacheArtwork(candidate, "poster")}>{uiLabel(language, "\u6d77\u62a5", "Poster")}</button>
            </div>
            {remoteBackdrops.length ? <div className="remoteBackdropGrid" aria-label="TMDB backdrops">{remoteBackdrops.slice(0, 6).map((url, index) => <button type="button" key={url} className="remoteBackdropButton" style={{ backgroundImage: "url(\"" + toAssetUrl(url) + "\")" }} onClick={() => onCacheArtwork(candidate, "backdrop", url)}><span>{index + 1}</span></button>)}</div> : null}
          </div>
        </article>;
      }) : <div className="emptyState compact">{uiLabel(language, "\u6b63\u5728\u641c\u7d22\u6216\u6682\u65e0\u5019\u9009\u3002", "Searching or no candidates yet.")}</div>}
    </div>
  </section>;
}

function BackdropPreviewCarousel({ choices, selectedIndex, language, onOpen }: { choices: ArtworkAsset[]; selectedIndex: number; language: UiLanguage; onOpen: (index: number) => void }) {
  const safeSelectedIndex = choices.length ? Math.max(0, Math.min(selectedIndex, choices.length - 1)) : 0;
  const [activeIndex, setActiveIndex] = useState(safeSelectedIndex);
  const [trackIndex, setTrackIndex] = useState(safeSelectedIndex);
  const [animated, setAnimated] = useState(true);
  const lastSelectedIndexRef = useRef(safeSelectedIndex);
  const normalizedIndex = choices.length ? activeIndex % choices.length : 0;
  const displayChoice = choices[normalizedIndex] ?? choices[0];
  const trackChoices = choices.length > 1 ? [...choices, choices[0]] : choices;
  const visibleTrackIndex = choices.length > 1 ? Math.min(trackIndex, choices.length) : normalizedIndex;

  useEffect(() => {
    const lastSelectedIndex = lastSelectedIndexRef.current;
    lastSelectedIndexRef.current = safeSelectedIndex;
    if (!choices.length) {
      setActiveIndex(0);
      setTrackIndex(0);
      return;
    }
    if (safeSelectedIndex !== lastSelectedIndex) {
      setAnimated(false);
      setActiveIndex(safeSelectedIndex);
      setTrackIndex(safeSelectedIndex);
      window.requestAnimationFrame(() => setAnimated(true));
    }
  }, [choices.length, safeSelectedIndex]);

  useEffect(() => {
    if (choices.length <= 1 || trackIndex !== choices.length) return;
    const resetTimer = window.setTimeout(() => {
      setAnimated(false);
      setTrackIndex(0);
      setActiveIndex(0);
      window.requestAnimationFrame(() => setAnimated(true));
    }, 940);
    return () => window.clearTimeout(resetTimer);
  }, [choices.length, trackIndex]);

  useEffect(() => {
    if (choices.length <= 1) return;
    const timer = window.setTimeout(() => {
      const nextTrackIndex = trackIndex + 1;
      setAnimated(true);
      setTrackIndex(nextTrackIndex);
      setActiveIndex((activeIndex + 1) % choices.length);
    }, 6500);
    return () => window.clearTimeout(timer);
  }, [activeIndex, choices.length, trackIndex]);

  if (!displayChoice) return null;
  return <button type="button" className="backdropPreviewCard" data-backdrop-index={normalizedIndex} data-backdrop-track-index={visibleTrackIndex} onClick={() => onOpen(normalizedIndex)}>
    <span>{uiLabel(language, "\u6a2a\u56fe", "Backdrop")}</span>
    <strong>{displayChoice.displayName}</strong>
    <div className="backdropPreviewViewport">
      <div className={animated ? "backdropPreviewTrack" : "backdropPreviewTrack isInstant"} style={{ transform: `translateX(-${visibleTrackIndex * 100}%)` }}>
        {trackChoices.map((choice, index) => <i key={`${choice.path}-${index}`} style={{ backgroundImage: "url(\"" + toAssetUrl(choice.path) + "\")" }} />)}
      </div>
    </div>
  </button>;
}

function BackdropViewer({ choices, index, language, onPick, onClose }: { choices: ArtworkAsset[]; index: number; language: UiLanguage; onPick: (index: number) => void; onClose: () => void }) {
  const choice = choices[index] ?? choices[0];
  useEffect(() => {
    if (choices.length <= 1) return;
    const timer = window.setTimeout(() => onPick(index + 1), 6500);
    return () => window.clearTimeout(timer);
  }, [choices.length, index, onPick]);
  return createPortal(<div className="backdropViewer" role="dialog" aria-modal="true" aria-label={uiLabel(language, "\u6a2a\u56fe\u67e5\u770b", "Backdrop viewer")}>
    <div className="backdropViewerPanel">
      <button type="button" className="backdropViewerClose" onClick={onClose} aria-label={uiLabel(language, "\u5173\u95ed", "Close")}>×</button>
      <div className="backdropViewerImageShell">
        <div key={choice.path} className="backdropViewerImage" data-backdrop-index={index} style={{ backgroundImage: "url(\"" + toAssetUrl(choice.path) + "\")" }} />
        <div className="backdropViewerNav">
          <button type="button" className="backdropViewerNavButton isPrevious" onClick={() => onPick(index - 1)} aria-label={uiLabel(language, "\u4e0a\u4e00\u5f20", "Previous")}><NavIcon id="chevronLeft" /></button>
          <button type="button" className="backdropViewerNavButton isNext" onClick={() => onPick(index + 1)} aria-label={uiLabel(language, "\u4e0b\u4e00\u5f20", "Next")}><NavIcon id="chevronRight" /></button>
        </div>
      </div>
      <div className="backdropViewerBar">
        <span>{index + 1} / {choices.length} · {choice.displayName}</span>
      </div>
    </div>
  </div>, document.body);
}

function BackgroundAssetStrip({ assets, selectedPath, fallbackWidePath, fallbackPosterPath, onSelect }: { assets: ArtworkAsset[]; selectedPath: string | null; fallbackWidePath: string | null; fallbackPosterPath: string | null; onSelect: (path: string) => void }) {
  const choices = buildBackgroundChoices(assets, fallbackWidePath, fallbackPosterPath);
  if (!choices.length) return null;
  return <section className="backgroundStrip" aria-label="Background artwork"><div className="backgroundChoices">{choices.map((choice) => <button type="button" key={choice.id + "-" + choice.path} aria-label={choice.displayName} className={selectedPath === choice.path ? "backgroundChoice isSelected" : "backgroundChoice"} onClick={() => onSelect(choice.path)} title={choice.displayName}><span className="backgroundThumb" style={{ backgroundImage: "url(\"" + toAssetUrl(choice.path) + "\")" }} /></button>)}</div></section>;
}

function MediaItemRail({ title, items, selectedItemId, onSelect, onOpen, emptyText = "\u626b\u63cf\u540e\uff0c\u8fd9\u91cc\u4f1a\u51fa\u73b0\u805a\u5408\u540e\u7684\u7535\u5f71\u3001\u7535\u89c6\u5267\u548c\u52a8\u6f2b\u5c01\u9762\u5899\u3002" }: { title: string; items: MediaItem[]; selectedItemId?: number; onSelect: (item: MediaItem) => void; onOpen: (item: MediaItem) => void; emptyText?: string }) {
  return <section className="mediaRail" aria-label={title}><div className="sectionHeader"><h3>{title}</h3><span>{items.length + " " + "\u4e2a\u6761\u76ee"}</span></div><div className="posterTrack">{items.length === 0 ? <div className="emptyState">{emptyText}</div> : items.map((item) => <button type="button" key={item.id} className={item.id === selectedItemId ? "posterCard isSelected" : "posterCard"} onMouseEnter={() => onSelect(item)} onFocus={() => onSelect(item)} onClick={() => onOpen(item)}><div className="posterArt" style={item.posterPath ? { backgroundImage: "url(\"" + toAssetUrl(item.posterPath) + "\")" } : undefined}><span>{kindLabel(item.mediaType)}</span></div><strong>{displayMediaTitle(item)}</strong><small>{[item.year, displayRating(item), watchStateLabel(item.watchState)].filter(Boolean).join(" / ")}</small></button>)}</div></section>;
}

function LibraryCard({ item, language = "zh-CN", titleSuffixContext, onOpen }: { item: MediaItem; language?: UiLanguage; titleSuffixContext: TitleSuffixContext; onOpen: () => void }) {
  return <button type="button" className="libraryCard" data-library-item-id={item.id} onClick={onOpen}><div className="libraryPoster" style={item.posterPath ? { backgroundImage: "url(\"" + toAssetUrl(item.posterPath) + "\")" } : undefined}>{!item.posterPath ? <><CategoryIcon kind={item.mediaType} /><span>{kindLabel(item.mediaType, language)}</span></> : <span className="libraryKindBadge">{kindLabel(item.mediaType, language)}</span>}</div><strong>{displayMediaTitle(item, language, titleSuffixContext)}</strong><small>{[item.year, formatRuntime(item.durationMs, language), item.genres, displayRating(item, language), watchStateLabel(item.watchState, language)].filter(Boolean).join(" / ")}</small></button>;
}

function CategoryTile({ label, count, onClick }: { label: string; count: number; onClick: () => void }) {
  return <button type="button" className="categoryTile" onClick={onClick}><span>{count}</span><strong>{label}</strong></button>;
}

function StatusLine({ isScanning, status, language = "zh-CN" }: { isScanning: boolean; status: string; language?: UiLanguage }) {
  return <div className="statusLine"><span>{isScanning ? uiLabel(language, "\u626b\u63cf\u4e2d", "Scanning") : uiLabel(language, "\u5c31\u7eea", "Ready")}</span><p>{status}</p></div>;
}

function buildPlayerChoices(players: PlayerCandidate[], selectedPath = ""): PlayerChoice[] {
  const bestById = new Map<string, PlayerCandidate>();
  for (const player of players) {
    const current = bestById.get(player.id);
    const isSelected = normalizePlayerPath(player.path) === selectedPath;
    const currentSelected = current ? normalizePlayerPath(current.path) === selectedPath : false;
    if (currentSelected && !isSelected) continue;
    if (isSelected || !current || playerRank(player) < playerRank(current)) bestById.set(player.id, player);
  }
  return PLAYER_CATALOG.map((catalog) => {
    const player = bestById.get(catalog.id);
    return {
      id: catalog.id,
      label: player ? playerChoiceLabel(player) : catalog.label,
      path: player?.exists ? player.path : "",
      exists: Boolean(player?.exists),
      downloadUrl: catalog.downloadUrl,
      statusLabel: player?.exists ? "\u5df2\u68c0\u6d4b\u5230" : "\u672c\u5730\u672a\u68c0\u6d4b\u5230",
    };
  });
}

function playerRank(player: PlayerCandidate) {
  const path = player.path.toLowerCase();
  let rank = player.exists ? 0 : 100;
  if (player.id === "potplayer") {
    if (path.includes("potplayermini64")) rank += 0;
    else if (path.includes("potplayermini.exe") && !path.includes("(x86)")) rank += 1;
    else rank += 2;
  }
  return rank;
}

function playerChoiceLabel(player: PlayerCandidate) {
  if (player.id === "potplayer") return player.path.toLowerCase().includes("potplayermini64") ? "PotPlayer 64-bit" : "PotPlayer";
  if (player.id === "mpv") return "mpv";
  return player.label;
}

function playerStatusLabel(player: PlayerChoice, language: UiLanguage) {
  return player.exists ? uiLabel(language, "\u5df2\u68c0\u6d4b\u5230", "Detected") : uiLabel(language, "\u672c\u5730\u672a\u68c0\u6d4b\u5230", "Not found locally");
}

function normalizePlayerPath(path: string) {
  return path.trim().replace(/\//g, "\\").toLowerCase();
}

function parseWindowMode(value: string | null): WindowMode {
  return value === "windowed" || value === "borderless" || value === "fullscreen" ? value : "fullscreen";
}

function parseExitBehavior(value: string | null): ExitBehavior {
  return value === "tray" || value === "exit" || value === "ask" ? value : "ask";
}

function windowModeLabel(mode: WindowMode, language: UiLanguage) {
  if (mode === "windowed") return uiLabel(language, "\u7a97\u53e3\u5316", "Windowed");
  if (mode === "borderless") return uiLabel(language, "\u65e0\u8fb9\u6846\u5168\u5c4f", "Borderless");
  return uiLabel(language, "\u5168\u5c4f", "Fullscreen");
}

function exitBehaviorLabel(mode: ExitBehavior, language: UiLanguage) {
  if (mode === "tray") return uiLabel(language, "\u6700\u5c0f\u5316\u5230\u6258\u76d8", "Minimize to tray");
  if (mode === "exit") return uiLabel(language, "\u76f4\u63a5\u9000\u51fa", "Exit directly");
  return uiLabel(language, "\u6bcf\u6b21\u8be2\u95ee", "Ask every time");
}

function detailBackgroundPreferenceKey(itemId: number) {
  return `${DETAIL_BACKGROUND_KEY_PREFIX}${itemId}`;
}

function backgroundPathPool(item: MediaItem, files: MediaFile[], assets: ArtworkAsset[]) {
  const paths = [
    ...assets.filter((asset) => asset.role === "wide").map((asset) => asset.path),
    item.backdropPath,
    ...files.map((file) => file.backdropPath),
    item.posterPath,
    ...files.map((file) => file.posterPath),
  ].filter((value): value is string => Boolean(value));
  return Array.from(new Set(paths));
}

function pickRandomBackgroundPath(item: MediaItem, files: MediaFile[], assets: ArtworkAsset[]) {
  const pool = backgroundPathPool(item, files, assets);
  if (!pool.length) return null;
  return pool[Math.floor(Math.random() * pool.length)];
}

function buildBackgroundChoices(assets: ArtworkAsset[], fallbackWidePath: string | null, fallbackPosterPath: string | null) {
  const choices: ArtworkAsset[] = [];
  const seen = new Set<string>();
  for (const asset of assets) {
    if (seen.has(asset.path)) continue;
    choices.push(asset);
    seen.add(asset.path);
  }
  if (fallbackWidePath && !seen.has(fallbackWidePath)) {
    choices.unshift({ id: -2, mediaItemId: 0, kind: "backdrop", source: "manual", path: fallbackWidePath, selected: false, createdAtMs: 0, role: "wide", displayName: "\u5f53\u524d\u80cc\u666f" });
    seen.add(fallbackWidePath);
  }
  if (fallbackPosterPath && !seen.has(fallbackPosterPath)) {
    choices.push({ id: -1, mediaItemId: 0, kind: "poster", source: "poster", path: fallbackPosterPath, selected: false, createdAtMs: 0, role: "poster", displayName: "\u6d77\u62a5\u88c1\u5207" });
  }
  return choices.slice(0, 14);
}

function seasonLabel(item: MediaItem, language: UiLanguage) {
  const season = seasonNumberFromIdentity(item.identityKey);
  if (season > 0) return isEnglish(language) ? "S" + String(season).padStart(2, "0") : "\u7b2c " + season + " \u5b63";
  return item.title;
}

type TitleSuffixContext = {
  seasonSuffixItemIds: Set<number>;
  moviePartSuffixItemIds: Set<number>;
};

function buildTitleSuffixContext(items: MediaItem[]): TitleSuffixContext {
  const seasonGroups = new Map<string, MediaItem[]>();
  const movieGroups = new Map<string, MediaItem[]>();
  for (const item of items) {
    const seasonPrefix = seasonIdentityPrefix(item.identityKey);
    if ((item.mediaType === "series" || item.mediaType === "anime") && seasonPrefix) {
      const group = seasonGroups.get(seasonPrefix) ?? [];
      group.push(item);
      seasonGroups.set(seasonPrefix, group);
    }
    const moviePrefix = moviePartSeriesKey(item.identityKey);
    if (item.mediaType === "movie" && moviePrefix) {
      const group = movieGroups.get(moviePrefix) ?? [];
      group.push(item);
      movieGroups.set(moviePrefix, group);
    }
  }
  const seasonSuffixItemIds = new Set<number>();
  const moviePartSuffixItemIds = new Set<number>();
  for (const group of seasonGroups.values()) {
    if (group.length > 1) group.forEach((item) => seasonSuffixItemIds.add(item.id));
  }
  for (const group of movieGroups.values()) {
    if (group.length > 1) group.forEach((item) => moviePartSuffixItemIds.add(item.id));
  }
  return { seasonSuffixItemIds, moviePartSuffixItemIds };
}

function displayMediaTitle(item: MediaItem, language: UiLanguage = "zh-CN", suffixContext?: TitleSuffixContext) {
  const title = item.title || item.originalTitle || "";
  const season = seasonNumberFromIdentity(item.identityKey);
  const showSeasonSuffix = suffixContext ? suffixContext.seasonSuffixItemIds.has(item.id) : true;
  if (!showSeasonSuffix && (item.mediaType === "series" || item.mediaType === "anime") && season > 0) {
    return stripExistingSeasonSuffix(title, season);
  }
  if (showSeasonSuffix && (item.mediaType === "series" || item.mediaType === "anime") && season > 0) {
    const baseTitle = stripExistingSeasonSuffix(title, season);
    return `${baseTitle} · ${seasonLabel(item, language)}`;
  }
  const part = moviePartNumberFromIdentity(item.identityKey);
  const showMoviePartSuffix = suffixContext ? suffixContext.moviePartSuffixItemIds.has(item.id) : true;
  if (showMoviePartSuffix && item.mediaType === "movie" && part > 0 && !titleAlreadyHasMoviePart(title, part)) {
    return `${title} · ${isEnglish(language) ? "Part " + part : "\u7b2c " + part + " \u90e8"}`;
  }
  return title;
}

function stripExistingSeasonSuffix(title: string, season: number) {
  const escapedSeason = String(season).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const chineseSeason = chineseOrdinalNumber(season);
  const patterns = [
    new RegExp(`\\s*[·\\-–—:]?\\s*season\\s*0?${escapedSeason}\\s*$`, "i"),
    new RegExp(`\\s*[·\\-–—:]?\\s*s0?${escapedSeason}\\s*$`, "i"),
    new RegExp(`\\s*[·\\-–—:]?\\s*第\\s*${escapedSeason}\\s*季\\s*$`),
    ...(chineseSeason ? [new RegExp(`\\s*[·\\-–—:]?\\s*第\\s*${chineseSeason}\\s*季\\s*$`)] : []),
  ];
  let cleaned = title;
  for (const pattern of patterns) cleaned = cleaned.replace(pattern, "");
  return cleaned.trim() || title;
}

function chineseOrdinalNumber(value: number) {
  const map: Record<number, string> = { 1: "\u4e00", 2: "\u4e8c", 3: "\u4e09", 4: "\u56db", 5: "\u4e94", 6: "\u516d", 7: "\u4e03", 8: "\u516b", 9: "\u4e5d", 10: "\u5341" };
  return map[value] ?? null;
}

function titleAlreadyHasMoviePart(title: string, part: number) {
  const lower = title.toLowerCase();
  const roman = romanNumeral(part)?.toLowerCase();
  return new RegExp(`(^|\\s)${part}($|\\s)`).test(lower)
    || Boolean(roman && new RegExp(`(^|\\s)${roman}($|\\s)`).test(lower))
    || title.includes(`\u7b2c${part}\u90e8`)
    || title.includes(`\u7b2c ${part} \u90e8`);
}

function seasonNumberFromIdentity(identityKey: string | null) {
  const match = identityKey?.match(/:s(\d{2})$/);
  return match ? Number(match[1]) : 0;
}

function seasonIdentityPrefix(identityKey: string | null) {
  const match = identityKey?.match(/^(.+):s\d{2}$/);
  return match ? match[1] : null;
}

function moviePartNumberFromIdentity(identityKey: string | null) {
  const match = identityKey?.match(/^movie:([^:]+):/);
  if (!match) return 0;
  return moviePartNumberFromText(match[1]);
}

function moviePartSeriesKey(identityKey: string | null) {
  const match = identityKey?.match(/^movie:([^:]+):/);
  if (!match) return null;
  const base = moviePartBaseText(match[1]);
  return base ? `movie:${base}` : null;
}

function moviePartBaseText(value: string) {
  return value
    .split(/\s+/)
    .filter((part) => !moviePartNumberFromText(part))
    .join(" ")
    .trim()
    .toLowerCase();
}

function moviePartNumberFromText(value: string) {
  const parts = value.split(/\s+/).filter(Boolean);
  for (const part of parts.slice(-4).reverse()) {
    const number = Number(part);
    if (Number.isInteger(number) && number >= 1 && number <= 20) return number;
    const roman = romanToNumber(part);
    if (roman > 0) return roman;
  }
  return 0;
}

function romanToNumber(value: string) {
  const map: Record<string, number> = { i: 1, ii: 2, iii: 3, iv: 4, v: 5, vi: 6, vii: 7, viii: 8, ix: 9, x: 10 };
  return map[value.toLowerCase()] ?? 0;
}

function romanNumeral(value: number) {
  const map: Record<number, string> = { 1: "I", 2: "II", 3: "III", 4: "IV", 5: "V", 6: "VI", 7: "VII", 8: "VIII", 9: "IX", 10: "X" };
  return map[value] ?? null;
}


function buildPlayableFileGroups(item: MediaItem, files: MediaFile[], fileWatchStates: FileWatchState[], language: UiLanguage): PlayableFileGroup[] {
  const stateByPath = new Map(fileWatchStates.map((state) => [state.mediaFilePath, state.watchState]));
  const sortedFiles = collapseDuplicateEpisodes(files.slice().sort(comparePlayableFiles));
  if (!sortedFiles.length) return [];
  const isSeriesLike = item.mediaType === "series" || item.mediaType === "anime" || sortedFiles.some((file) => file.season || file.episode);

  if (!isSeriesLike) {
    const single = sortedFiles.length === 1;
    return [{
      id: single ? "primary" : "versions",
      title: single ? "" : uiLabel(language, "\u9009\u62e9\u7248\u672c", "Choose version"),
      subtitle: single ? "" : uiLabel(language, sortedFiles.length + " \u4e2a\u7248\u672c", sortedFiles.length + " versions"),
      kind: single ? "single" : "versions",
      showHeader: !single,
      entries: sortedFiles.map((file, entryIndex) => buildPlayableEntry(file, item, entryIndex, stateByPath.get(file.path) ?? "unwatched", language, false, single)),
    }];
  }

  if (sortedFiles.length === 1) {
    return [{
      id: "primary",
      title: "",
      subtitle: "",
      kind: "single",
      showHeader: false,
      entries: sortedFiles.map((file, entryIndex) => buildPlayableEntry(file, item, entryIndex, stateByPath.get(file.path) ?? "unwatched", language, true, true)),
    }];
  }

  const seasonMap = new Map<number, MediaFile[]>();
  for (const file of sortedFiles) {
    const season = file.season ?? 1;
    const entries = seasonMap.get(season) ?? [];
    entries.push(file);
    seasonMap.set(season, entries);
  }

  const seasons = Array.from(seasonMap.entries()).sort(([a], [b]) => a - b);
  const singleSeason = seasons.length === 1;
  return seasons.map(([season, seasonFiles]) => ({
    id: "season-" + season,
    title: singleSeason ? uiLabel(language, "\u9009\u96c6", "Episodes") : isEnglish(language) ? "Season " + season : "\u7b2c " + season + " \u5b63",
    subtitle: isEnglish(language) ? seasonFiles.length + " episodes" : seasonFiles.length + " \u96c6",
    kind: "episodes",
    showHeader: true,
    entries: seasonFiles.map((file, entryIndex) => buildPlayableEntry(file, item, entryIndex, stateByPath.get(file.path) ?? "unwatched", language, true, false)),
  }));
}

function buildPlayableEntry(file: MediaFile, item: MediaItem, index: number, state: WatchState, language: UiLanguage, seriesLike: boolean, single: boolean): PlayableFileEntry {
  const quality = qualityLabel(file);
  const label = seriesLike ? episodeLabel(file, index, language, single) : versionLabel(file, index, language, single);
  const title = playableTitle(file, item, language, seriesLike, single);
  const detail = [quality, file.extension.toUpperCase(), formatBytes(file.sizeBytes), watchStateLabel(state, language)].filter(Boolean).join(" / ");
  return { file, label, title, detail, state, accessibleLabel: [label, title, detail].filter(Boolean).join(" / ") };
}

function comparePlayableFiles(a: MediaFile, b: MediaFile) {
  return (a.season ?? 0) - (b.season ?? 0)
    || playableEpisodeSortKey(a) - playableEpisodeSortKey(b)
    || qualityRank(b) - qualityRank(a)
    || a.title.localeCompare(b.title, "zh-Hans-CN");
}

function playableEpisodeSortKey(file: MediaFile) {
  return file.episodeSortKey ?? (file.episode ? file.episode * 1000 : 0);
}

function collapseDuplicateEpisodes(files: MediaFile[]) {
  const bestByEpisode = new Map<string, MediaFile>();
  const passthrough: MediaFile[] = [];
  for (const file of files) {
    if (!file.episode) {
      passthrough.push(file);
      continue;
    }
    const key = `${file.season ?? 1}:${playableEpisodeSortKey(file)}`;
    const current = bestByEpisode.get(key);
    bestByEpisode.set(key, current ? betterPlayableFile(current, file) : file);
  }
  return [...passthrough, ...Array.from(bestByEpisode.values())].sort(comparePlayableFiles);
}

function betterPlayableFile(a: MediaFile, b: MediaFile) {
  const quality = qualityRank(b) - qualityRank(a);
  if (quality > 0) return b;
  if (quality < 0) return a;
  const depth = pathDepth(a.relativePath) - pathDepth(b.relativePath);
  if (depth > 0) return b;
  if (depth < 0) return a;
  return b.sizeBytes > a.sizeBytes ? b : a;
}

function pathDepth(value: string) {
  return value.split(/[\\/]+/).filter(Boolean).length;
}

function pickResumeFile(files: MediaFile[], fileWatchStates: FileWatchState[]) {
  if (!files.length) return undefined;
  const fileByPath = new Map(files.map((file) => [file.path, file]));
  const recentState = fileWatchStates
    .filter((state) => state.lastPlayedAtMs && fileByPath.has(state.mediaFilePath))
    .sort((a, b) => (b.lastPlayedAtMs ?? 0) - (a.lastPlayedAtMs ?? 0))[0];
  if (recentState) return fileByPath.get(recentState.mediaFilePath);
  const stateByPath = new Map(fileWatchStates.map((state) => [state.mediaFilePath, state.watchState]));
  return collapseDuplicateEpisodes(files)
    .find((file) => stateByPath.get(file.path) !== "watched") ?? collapseDuplicateEpisodes(files)[0] ?? files[0];
}

function versionLabel(file: MediaFile, index: number, language: UiLanguage, single: boolean) {
  const quality = qualityLabel(file);
  if (quality) return quality;
  if (single) return uiLabel(language, "\u64ad\u653e\u6587\u4ef6", "Playable file");
  return uiLabel(language, "\u7248\u672c " + (index + 1), "Version " + (index + 1));
}

function episodeLabel(file: MediaFile, index: number, language: UiLanguage, single: boolean) {
  const episode = file.episodeLabel || (file.episode ? String(file.episode) : "");
  if (episode) return isEnglish(language) ? "Episode " + episode : "\u7b2c " + episode + " \u96c6";
  if (single) return uiLabel(language, "\u64ad\u653e\u6587\u4ef6", "Playable file");
  return isEnglish(language) ? "Episode " + (index + 1) : "\u7b2c " + (index + 1) + " \u96c6";
}

function playableTitle(file: MediaFile, item: MediaItem, language: UiLanguage, seriesLike: boolean, single = false) {
  const cleaned = cleanPlayableTitle(file, item);
  if (cleaned && cleaned !== item.title && cleaned !== file.groupTitle) return cleaned;
  const episode = file.episodeLabel || (file.episode ? String(file.episode) : "");
  if (seriesLike && episode && !single) return isEnglish(language) ? "Episode " + episode : "\u7b2c " + episode + " \u96c6";
  return item.title || file.title;
}

function cleanPlayableTitle(file: MediaFile, item: MediaItem) {
  const stem = file.fileName.replace(new RegExp("\\." + escapeRegExp(file.extension) + "$", "i"), "");
  let value = stem
    .replace(/\[[^\]]*\]/g, " ")
    .replace(/[._-]+/g, " ")
    .replace(/\bS\d{1,2}E\d{1,3}\b/gi, " ")
    .replace(/\b(?:EP?|Episode)\s*\d{1,3}\b/gi, " ")
    .replace(new RegExp("\\u7b2c\\s*[\\d\\u96f6\\u3007\\u4e00\\u4e8c\\u4e09\\u56db\\u4e94\\u516d\\u4e03\\u516b\\u4e5d\\u5341\\u4e24]+\\s*[\\u5b63\\u96c6]", "g"), " ")
    .replace(/\b(?:2160p|1080p|720p|480p|4k|uhd|hdr10|hdr|dv|dolby vision|bluray|web\s?dl|webrip|remux|x265|x264|h\.?265|h\.?264|hevc|aac|dts|truehd|atmos|proper|repack)\b/gi, " ")
    .replace(/\b(?:19|20)\d{2}\b/g, " ");
  for (const known of [item.title, item.originalTitle, file.groupTitle]) {
    if (known) value = value.replace(new RegExp(escapeRegExp(known), "gi"), " ");
  }
  value = compactDisplaySpaces(value);
  return value.length > 1 ? value : "";
}

function qualityLabel(file: MediaFile) {
  const text = file.fileName + " " + file.relativePath;
  const tags: string[] = [];
  if (/2160p|\b4k\b|uhd/i.test(text)) tags.push("4K");
  else if (/1080p/i.test(text)) tags.push("1080p");
  else if (/720p/i.test(text)) tags.push("720p");
  if (/dolby\s*vision|\bdv\b/i.test(text)) tags.push("Dolby Vision");
  else if (/hdr10/i.test(text)) tags.push("HDR10");
  else if (/\bhdr\b/i.test(text)) tags.push("HDR");
  if (/remux/i.test(text)) tags.push("REMUX");
  else if (/blu\s?ray/i.test(text)) tags.push("Blu-ray");
  else if (/web\s?dl/i.test(text)) tags.push("WEB-DL");
  if (/x265|h\.?265|hevc/i.test(text)) tags.push("HEVC");
  else if (/x264|h\.?264/i.test(text)) tags.push("H.264");
  return tags.slice(0, 4).join(" / ");
}

function qualityRank(file: MediaFile) {
  const text = file.fileName + " " + file.relativePath;
  let score = 0;
  if (/2160p|\b4k\b|uhd/i.test(text)) score += 40;
  else if (/1080p/i.test(text)) score += 30;
  else if (/720p/i.test(text)) score += 20;
  if (/remux/i.test(text)) score += 8;
  if (/hdr|dolby\s*vision|\bdv\b/i.test(text)) score += 5;
  if (/x265|h\.?265|hevc/i.test(text)) score += 2;
  return score;
}

function playableSummary(item: MediaItem, groups: PlayableFileGroup[], fileCount: number, language: UiLanguage) {
  if (!fileCount) return uiLabel(language, "\u6682\u65e0\u53ef\u64ad\u653e\u6587\u4ef6", "No playable files");
  const playableCount = groups.reduce((total, group) => total + group.entries.length, 0);
  if (playableCount <= 1) return uiLabel(language, "\u53ef\u64ad\u653e", "Ready to play");
  if (groups.some((group) => group.kind === "episodes")) return isEnglish(language) ? playableCount + " episodes" : playableCount + " \u96c6";
  return uiLabel(language, playableCount + " \u4e2a\u7248\u672c", playableCount + " versions");
}

function compactDisplaySpaces(value: string) {
  return value.replace(/\s+/g, " ").trim();
}

function escapeRegExp(value: string) {
  return value.replace(/[|\\{}()[\]^$+*?.]/g, "\\$&");
}

function itemToDraft(item: MediaItem): ManualEditDraft {
  return { id: item.id, mediaType: item.mediaType, title: item.title, originalTitle: item.originalTitle ?? "", year: item.year ? String(item.year) : "", overview: item.overview ?? "", rating: item.rating ? String(item.rating) : "", countries: item.countries ?? "", genres: item.genres ?? "", posterPath: item.posterPath ?? "", backdropPath: item.backdropPath ?? "" };
}

function playActionLabel(item: MediaItem, language: UiLanguage) {
  return item.watchState === "watching" ? uiLabel(language, "\u7ee7\u7eed\u64ad\u653e", "Continue") : uiLabel(language, "\u64ad\u653e", "Play");
}

function buildHomeRailItems(items: MediaItem[], personalSections: PersonalSections, filterId: HomeFilterId, shuffleSeed = 0) {
  const itemById = new Map(items.map((item) => [item.id, item]));
  const fromPersonal = (personalItems: MediaItem[]) => personalItems.map((item) => itemById.get(item.id)).filter((item): item is MediaItem => Boolean(item));
  let candidates: MediaItem[];
  if (filterId === "continue") {
    candidates = fromPersonal(personalSections.continueWatching);
    if (!candidates.length) candidates = items.filter((item) => item.watchState === "watching");
  } else if (filterId === "favorites") {
    const favoriteIds = new Set(personalSections.favorites.map((item) => item.id));
    candidates = items.filter((item) => item.isFavorite || favoriteIds.has(item.id));
  } else if (filterId === "highRated") {
    const highRatedIds = new Set(personalSections.highRated.map((item) => item.id));
    candidates = items.filter((item) => (item.rating ?? 0) >= 8 || highRatedIds.has(item.id));
  } else if (filterId === "all") {
    candidates = items;
  } else {
    candidates = items.filter((item) => item.mediaType === filterId);
  }
  return sortHomeRailItems(uniqueMediaItems(candidates), filterId, shuffleSeed);
}

function uniqueMediaItems(items: MediaItem[]) {
  const seen = new Set<number>();
  const result: MediaItem[] = [];
  for (const item of items) {
    if (seen.has(item.id)) continue;
    seen.add(item.id);
    result.push(item);
  }
  return result;
}

function sortHomeRailItems(items: MediaItem[], filterId: HomeFilterId, shuffleSeed = 0) {
  const watchPriority: Record<WatchState, number> = { watching: 0, unwatched: 1, watched: 2 };
  if (usesStatusBucketedHomeOrder(filterId)) {
    return items.slice().sort((a, b) => {
      const bucket = homeOrderBucket(a) - homeOrderBucket(b);
      if (bucket !== 0) return bucket;
      if (a.watchState === "watching") {
        const played = (b.lastPlayedAtMs ?? 0) - (a.lastPlayedAtMs ?? 0);
        if (played !== 0) return played;
        const updated = b.updatedAtMs - a.updatedAtMs;
        if (updated !== 0) return updated;
        return compareMediaTitle(a, b);
      }
      if (a.watchState === "watched") {
        return compareMediaTitle(a, b);
      }
      const shuffled = shuffledHomeItemScore(a, shuffleSeed) - shuffledHomeItemScore(b, shuffleSeed);
      if (shuffled !== 0) return shuffled;
      return compareMediaTitle(a, b);
    });
  }
  return items.slice().sort((a, b) => {
    const played = (b.lastPlayedAtMs ?? 0) - (a.lastPlayedAtMs ?? 0);
    if (played !== 0) return played;
    if (filterId === "continue") {
      const state = watchPriority[a.watchState] - watchPriority[b.watchState];
      if (state !== 0) return state;
    }
    if (filterId === "highRated") {
      const rating = (b.rating ?? 0) - (a.rating ?? 0);
      if (rating !== 0) return rating;
    }
    const updated = b.updatedAtMs - a.updatedAtMs;
    if (updated !== 0) return updated;
    const rating = (b.rating ?? 0) - (a.rating ?? 0);
    if (rating !== 0) return rating;
    return compareMediaTitle(a, b);
  });
}

function usesStatusBucketedHomeOrder(filterId: HomeFilterId) {
  return filterId === "all" || filterId === "movie" || filterId === "series" || filterId === "anime" || filterId === "unknown";
}

function homeOrderBucket(item: MediaItem) {
  if (item.watchState === "watching") return 0;
  if (item.watchState === "watched") return 2;
  return 1;
}

function createHomeShuffleSeed() {
  return (Date.now() ^ Math.floor(Math.random() * 0xffffffff)) >>> 0;
}

function shuffledHomeItemScore(item: MediaItem, seed: number) {
  let value = (item.id ^ seed) >>> 0;
  value = Math.imul(value ^ (value >>> 16), 0x7feb352d);
  value = Math.imul(value ^ (value >>> 15), 0x846ca68b);
  return (value ^ (value >>> 16)) >>> 0;
}

function compareMediaTitle(a: MediaItem, b: MediaItem) {
  return a.title.localeCompare(b.title, "zh-Hans-CN") || a.id - b.id;
}
function groupMediaItems(items: MediaItem[]) {
  return items.reduce((acc, item) => {
    acc[item.mediaType] += 1;
    return acc;
  }, { movie: 0, series: 0, anime: 0, unknown: 0 } as Record<MediaKind, number>);
}

function buildFacets(items: MediaItem[]) {
  return {
    genres: splitUnique(items.flatMap((item) => splitField(item.genres))),
    countries: splitUnique(items.flatMap((item) => splitField(item.countries))),
    years: Array.from(new Set(items.map((item) => item.year).filter((value): value is number => Boolean(value)))).sort((a, b) => b - a),
  };
}

function splitField(value: string | null) {
  return value?.split(/[,\u3001\uff0c]/).map((part) => part.trim()).filter(Boolean) ?? [];
}

function splitUnique(values: string[]) {
  return Array.from(new Set(values)).slice(0, 24);
}

function isEnglish(language: UiLanguage) {
  return language === "en-US";
}

function uiLabel(language: UiLanguage, zh: string, en: string) {
  return isEnglish(language) ? en : zh;
}

function sleep(ms: number) {
  return new Promise<void>((resolve) => window.setTimeout(resolve, ms));
}

function looksLikeReadAccessToken(value: string) {
  const trimmed = value.trim();
  return trimmed.startsWith("eyJ") && (trimmed.match(/\./g)?.length ?? 0) >= 2;
}

function kindLabel(kind: MediaKind, language: UiLanguage = "zh-CN") {
  if (kind === "series") return uiLabel(language, "\u7535\u89c6\u5267", "Series");
  if (kind === "anime") return uiLabel(language, "\u52a8\u6f2b", "Anime");
  if (kind === "unknown") return uiLabel(language, "\u5f85\u786e\u8ba4", "Pending");
  return uiLabel(language, "\u7535\u5f71", "Movie");
}

function libraryFilterLabel(filter: LibraryFilter, language: UiLanguage) {
  if (filter.id === "all") return uiLabel(language, "\u5168\u90e8", "All");
  if (filter.id === "movie") return kindLabel("movie", language);
  if (filter.id === "series") return kindLabel("series", language);
  if (filter.id === "anime") return kindLabel("anime", language);
  if (filter.id === "unknown") return kindLabel("unknown", language);
  if (filter.id === "favorites") return uiLabel(language, "\u6536\u85cf", "Favorites");
  if (filter.id === "highRated") return uiLabel(language, "\u9ad8\u8bc4\u5206", "Top rated");
  return filter.label;
}

function watchStateLabel(state: WatchState, language: UiLanguage = "zh-CN") {
  if (state === "watched") return uiLabel(language, "\u5df2\u770b\u5b8c", "Watched");
  if (state === "watching") return uiLabel(language, "\u89c2\u770b\u4e2d", "Watching");
  return uiLabel(language, "\u672a\u770b", "Unwatched");
}

const END_CREDITS_OFFSET_MINUTES = 2;

function formatRuntime(durationMs: number | null | undefined, language: UiLanguage = "zh-CN") {
  if (!durationMs || durationMs <= 0) return null;
  const totalMinutes = Math.max(1, Math.round(durationMs / 60000) - END_CREDITS_OFFSET_MINUTES);
  return isEnglish(language) ? `${totalMinutes} min` : `${totalMinutes} \u5206\u949f`;
}

function homeBadgeText(item: MediaItem, activeFilterId: HomeFilterId, activeFilterLabel: string, language: UiLanguage) {
  const kind = kindLabel(item.mediaType, language);
  const state = watchStateLabel(item.watchState, language);
  const filterKindMap: Partial<Record<HomeFilterId, MediaKind>> = { movie: "movie", series: "series", anime: "anime", unknown: "unknown" };
  const shouldShowFilter = activeFilterId !== "all" && filterKindMap[activeFilterId] !== item.mediaType;
  return [shouldShowFilter ? activeFilterLabel : null, kind, state].filter(Boolean).join(" / ");
}

function displayRating(item: MediaItem, language: UiLanguage = "zh-CN") {
  if (item.rating == null) return null;
  const value = item.rating.toFixed(1);
  return isEnglish(language) ? `External rating ${value}` : `\u5916\u90e8\u8bc4\u5206 ${value}`;
}

function candidateRatingLabel(candidate: MetadataCandidate, language: UiLanguage = "zh-CN") {
  if (candidate.rating == null) return null;
  const source = providerLabel(candidate.provider);
  return isEnglish(language) ? `${source} rating ${candidate.rating.toFixed(1)}` : `${source} \u8bc4\u5206 ${candidate.rating.toFixed(1)}`;
}

function formatDate(value: number, language: UiLanguage = "zh-CN") {
  return new Date(value).toLocaleDateString(language, { month: "2-digit", day: "2-digit" });
}

function providerLabel(provider: string) {
  if (provider === "tmdb") return "TMDB";
  if (provider === "bangumi") return "Bangumi";
  return provider;
}

function formatBytes(value: number) {
  if (value < 1024) return `${value} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let size = value / 1024;
  let unitIndex = 0;
  while (size >= 1024 && unitIndex < units.length - 1) {
    size /= 1024;
    unitIndex += 1;
  }
  return `${size.toFixed(size >= 10 ? 1 : 2)} ${units[unitIndex]}`;
}

function librarySummary(sources: MediaSource[], items: MediaItem[], language: UiLanguage = "zh-CN") {
  if (!sources.length) return uiLabel(language, "\u5c1a\u672a\u9009\u62e9\u5a92\u4f53\u76ee\u5f55", "No media folders selected");
  return isEnglish(language) ? `${sources.length} sources, ${items.length} media items in the database` : `\u5df2\u914d\u7f6e ${sources.length} \u4e2a\u5a92\u4f53\u6e90\uff0c\u6570\u636e\u5e93\u4e2d\u6709 ${items.length} \u4e2a\u5a92\u4f53\u6761\u76ee`;
}

function parsePlayerArgs(value: string) {
  return value.match(/"[^"]+"|'[^']+'|\S+/g)?.map((part: string) => part.replace(/^["']|["']$/g, "")).filter(Boolean) ?? [];
}

function friendlyErrorMessage(error: unknown) {
  const message = String(error instanceof Error ? error.message : error).trim();
  const lower = message.toLowerCase();
  if (lower.includes("default tmdb api key") || lower.includes("tmdb api key is unavailable")) {
    return "\u5f53\u524d\u7248\u672c\u6ca1\u6709\u53ef\u7528\u7684\u9ed8\u8ba4 TMDB Key\uff0c\u8bf7\u5728\u9ad8\u7ea7 API \u914d\u7f6e\u4e2d\u586b\u5199\u81ea\u5df1\u7684 Key\uff0c\u6216\u4f7f\u7528\u5df2\u6ce8\u5165\u9ed8\u8ba4 Key \u7684\u5b89\u88c5\u5305\u3002";
  }
  if (lower.includes("metadata_parse_failed")) {
    return "\u8054\u7f51\u8bc6\u522b\u54cd\u5e94\u89e3\u6790\u5931\u8d25\uff0c\u670d\u52a1\u7aef\u8fd4\u56de\u7684\u6570\u636e\u4e0d\u662f\u9884\u671f\u683c\u5f0f\u3002";
  }
  if (lower.includes("metadata_timeout")) {
    return "\u8054\u7f51\u8bc6\u522b\u8fde\u63a5\u8d85\u65f6\uff0c\u8bf7\u7a0d\u540e\u91cd\u8bd5\u3002";
  }
  if (lower.includes("metadata_rate_limited")) {
    return "\u8054\u7f51\u8bc6\u522b\u8bf7\u6c42\u592a\u9891\u7e41\uff0c\u8bf7\u7a0d\u540e\u518d\u8bd5\u3002";
  }
  if (lower.includes("metadata_provider_failed")) {
    return "\u5143\u6570\u636e\u670d\u52a1\u6682\u65f6\u4e0d\u53ef\u7528\uff0c\u8bf7\u7a0d\u540e\u91cd\u8bd5\u3002";
  }
  if (lower.includes("metadata_network_failed")) {
    return "\u8054\u7f51\u8bc6\u522b\u8fde\u63a5\u5931\u8d25\uff0c\u8bf7\u68c0\u67e5\u9632\u706b\u5899\u3001\u4ee3\u7406\u6216 DNS \u8bbe\u7f6e\u3002";
  }
  if (lower.includes("authentication") || lower.includes("unauthorized") || lower.includes("401") || lower.includes("403")) {
    return "\u8054\u7f51\u8bc6\u522b\u8ba4\u8bc1\u5931\u8d25\uff0c\u8bf7\u68c0\u67e5 API Key \u6216 Token \u662f\u5426\u53ef\u7528\u3002";
  }
  if (lower.includes("rate limit") || lower.includes("429") || lower.includes("too many")) {
    return "\u8054\u7f51\u8bc6\u522b\u8bf7\u6c42\u592a\u9891\u7e41\uff0c\u8bf7\u7a0d\u540e\u518d\u8bd5\u3002";
  }
  if (lower.includes("timed out") || lower.includes("timeout")) {
    return "\u8054\u7f51\u8bc6\u522b\u8fde\u63a5\u8d85\u65f6\uff0c\u8bf7\u68c0\u67e5\u7f51\u7edc\u540e\u91cd\u8bd5\u3002";
  }
  if (lower.includes("network") || lower.includes("fetch") || lower.includes("request failed")) {
    return "\u8054\u7f51\u8bc6\u522b\u8bf7\u6c42\u5931\u8d25\uff0c\u8bf7\u68c0\u67e5\u7f51\u7edc\u8fde\u63a5\u3002";
  }
  return message || "\u672a\u77e5\u9519\u8bef\u3002";
}

function toAssetUrl(path: string) {
  if (path.startsWith("data:") || path.startsWith("http://") || path.startsWith("https://")) return path;
  return convertFileSrc(path);
}

export default App;
