import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { SpectrumVisualizer } from "./renderer/visualizer";
import type { AppConfig, AudioStatus, SpectrumFrame } from "./types";

const shell = document.getElementById("app-shell") as HTMLDivElement;
const canvas = document.getElementById("spectrum-canvas") as HTMLCanvasElement;

const hudSource = document.getElementById("hud-source") as HTMLButtonElement;
const hudSourceDot = document.getElementById("hud-source-dot") as HTMLSpanElement;
const hudSourceLabel = document.getElementById("hud-source-label") as HTMLSpanElement;
const hudTransparent = document.getElementById("hud-transparent") as HTMLButtonElement;
const hudPin = document.getElementById("hud-pin") as HTMLButtonElement;
const hudLock = document.getElementById("hud-lock") as HTMLButtonElement;
const hudMirror = document.getElementById("hud-mirror") as HTMLButtonElement;
const hudClickThrough = document.getElementById("hud-click-through") as HTMLButtonElement;
const hudSettings = document.getElementById("hud-settings") as HTMLButtonElement;
const hudHide = document.getElementById("hud-hide") as HTMLButtonElement;

const banner = document.getElementById("status-banner") as HTMLDivElement;
const bannerText = document.getElementById("status-banner-text") as HTMLSpanElement;
const bannerAction = document.getElementById("status-banner-action") as HTMLButtonElement;
const bannerRetry = document.getElementById("status-banner-retry") as HTMLButtonElement;

const appWindow = getCurrentWindow();
let currentConfig: AppConfig | null = null;
let currentStatus: AudioStatus | null = null;
let visualizer: SpectrumVisualizer | null = null;
let hudHideTimer: number | null = null;

function showHudTemporarily(): void {
  if (currentConfig?.window.click_through) return;
  shell.classList.add("hud-visible");
  if (hudHideTimer !== null) {
    window.clearTimeout(hudHideTimer);
    hudHideTimer = null;
  }
}

function scheduleHudHide(): void {
  if (hudHideTimer !== null) {
    window.clearTimeout(hudHideTimer);
  }
  hudHideTimer = window.setTimeout(() => {
    shell.classList.remove("hud-visible");
  }, 1150);
}

function syncHud(): void {
  if (!currentConfig) return;
  const src = currentConfig.audio.source;
  hudSourceLabel.textContent = src === "system" ? "系统" : src === "microphone" ? "麦" : "测试";
  hudSourceDot.classList.remove("mic", "test", "err");
  if (currentStatus?.error) {
    hudSourceDot.classList.add("err");
  } else if (src === "microphone") {
    hudSourceDot.classList.add("mic");
  } else if (src === "test_signal") {
    hudSourceDot.classList.add("test");
  }

  hudTransparent.classList.toggle("active", currentConfig.colors.background_mode === "transparent");
  hudPin.classList.toggle("active", currentConfig.window.always_on_top);
  hudLock.classList.toggle("active", currentConfig.window.lock_aspect_ratio);
  hudMirror.classList.toggle("active", currentConfig.window.mirror_x);
  hudClickThrough.classList.toggle("active", currentConfig.window.click_through);

  const ct = currentConfig.window.click_through;
  document.documentElement.classList.toggle("click-through", ct);
  if (ct) {
    shell.classList.remove("hud-visible");
    if (hudHideTimer !== null) {
      window.clearTimeout(hudHideTimer);
      hudHideTimer = null;
    }
  }
  appWindow.setIgnoreCursorEvents(ct).catch(() => {});
}

function syncBanner(): void {
  if (!currentStatus || !currentStatus.error) {
    banner.hidden = true;
    return;
  }
  banner.hidden = false;
  bannerText.textContent = currentStatus.error;
  bannerAction.hidden = !currentStatus.permission_required;
}

async function patchConfig(mutator: (cfg: AppConfig) => void): Promise<void> {
  if (!currentConfig) return;
  const next: AppConfig = structuredClone(currentConfig);
  mutator(next);
  currentConfig = await invoke<AppConfig>("update_config", { newConfig: next });
  visualizer?.updateConfig(currentConfig);
  syncHud();
}

async function bootstrap(): Promise<void> {
  currentConfig = await invoke<AppConfig>("get_config");
  currentStatus = await invoke<AudioStatus>("get_audio_status");

  visualizer = new SpectrumVisualizer(canvas, currentConfig);
  syncHud();
  syncBanner();

  await listen<SpectrumFrame>("spectrum-frame", (event) => {
    visualizer?.pushFrame(event.payload);
  });

  await listen<AppConfig>("config-updated", (event) => {
    currentConfig = event.payload;
    visualizer?.updateConfig(currentConfig);
    syncHud();
  });

  await listen<AudioStatus>("audio-status-updated", (event) => {
    currentStatus = event.payload;
    syncHud();
    syncBanner();
  });

  // Drag frameless window by canvas background
  canvas.addEventListener("pointerdown", (e) => {
    if (currentConfig?.window.click_through) return;
    if (e.button === 0 && e.target === canvas) {
      appWindow.startDragging().catch(() => {});
    }
  });

  // Double-click canvas opens settings studio quickly
  canvas.addEventListener("dblclick", () => {
    if (currentConfig?.window.click_through) return;
    invoke("open_settings_window").catch(() => {});
  });

  // 8-direction frameless resize grips (with macOS JS fallback since tao drag_resize_window is unsupported on macOS)
  document.querySelectorAll<HTMLDivElement>(".resize-grip").forEach((grip) => {
    grip.addEventListener("pointerdown", async (e) => {
      if (e.button !== 0 || currentConfig?.window.click_through) return;
      e.preventDefault();
      e.stopPropagation();
      const dir = grip.dataset.resize as
        | "North"
        | "South"
        | "East"
        | "West"
        | "NorthWest"
        | "NorthEast"
        | "SouthWest"
        | "SouthEast";
      try {
        await appWindow.startResizeDragging(dir);
      } catch {
        const startX = e.screenX;
        const startY = e.screenY;
        const scale = await appWindow.scaleFactor().catch(() => 1);
        const pos = await appWindow.outerPosition().catch(() => null);
        const sz = await appWindow.innerSize().catch(() => null);
        if (!pos || !sz) return;

        const baseX = pos.x / scale;
        const baseY = pos.y / scale;
        const baseW = sz.width / scale;
        const baseH = sz.height / scale;
        const lock = currentConfig?.window.lock_aspect_ratio ?? false;
        const ratio = currentConfig?.window.aspect_ratio || baseW / Math.max(1, baseH);
        const fromW = dir.includes("West");
        const fromE = dir.includes("East");
        const fromN = dir.includes("North");
        const fromS = dir.includes("South");

        grip.setPointerCapture(e.pointerId);
        let rafPending = false;
        let lastMove: PointerEvent | null = null;

        const applyMove = (ev: PointerEvent) => {
          const dx = ev.screenX - startX;
          const dy = ev.screenY - startY;
          let newW = baseW;
          let newH = baseH;
          let newX = baseX;
          let newY = baseY;

          if (fromE) newW = Math.max(240, baseW + dx);
          if (fromW) {
            newW = Math.max(240, baseW - dx);
            newX = baseX + (baseW - newW);
          }
          if (fromS) newH = Math.max(80, baseH + dy);
          if (fromN) {
            newH = Math.max(80, baseH - dy);
            newY = baseY + (baseH - newH);
          }

          if (lock && Number.isFinite(ratio) && ratio > 0.2) {
            if (fromE || fromW) {
              newH = Math.max(80, newW / ratio);
              newW = Math.max(240, newH * ratio);
              if (fromW) newX = baseX + (baseW - newW);
              if (fromN) newY = baseY + (baseH - newH);
            } else {
              newW = Math.max(240, newH * ratio);
              newH = Math.max(80, newW / ratio);
              if (fromN) newY = baseY + (baseH - newH);
            }
          }

          invoke("resize_main_window", {
            x: fromW || fromN ? newX : null,
            y: fromW || fromN ? newY : null,
            width: newW,
            height: newH,
          }).catch(() => {});
        };

        const onMove = (ev: PointerEvent) => {
          lastMove = ev;
          if (rafPending) return;
          rafPending = true;
          requestAnimationFrame(() => {
            rafPending = false;
            if (lastMove) applyMove(lastMove);
          });
        };

        const onUp = () => {
          grip.removeEventListener("pointermove", onMove);
          grip.removeEventListener("pointerup", onUp);
          grip.removeEventListener("pointercancel", onUp);
        };

        grip.addEventListener("pointermove", onMove);
        grip.addEventListener("pointerup", onUp);
        grip.addEventListener("pointercancel", onUp);
      }
    });
  });

  // Hover-reveal mini HUD
  shell.addEventListener("pointerenter", showHudTemporarily);
  shell.addEventListener("pointermove", showHudTemporarily);
  shell.addEventListener("pointerleave", scheduleHudHide);

  hudSource.addEventListener("click", async () => {
    currentStatus = await invoke<AudioStatus>("switch_audio_source", { source: null });
    syncHud();
    syncBanner();
  });

  hudTransparent.addEventListener("click", () => {
    void patchConfig((cfg) => {
      cfg.colors.background_mode =
        cfg.colors.background_mode === "solid" ? "transparent" : "solid";
    });
  });

  hudPin.addEventListener("click", () => {
    void patchConfig((cfg) => {
      cfg.window.always_on_top = !cfg.window.always_on_top;
    });
  });

  hudLock.addEventListener("click", async () => {
    if (!currentConfig) return;
    if (currentConfig.window.lock_aspect_ratio) {
      await patchConfig((cfg) => {
        cfg.window.lock_aspect_ratio = false;
      });
    } else {
      currentConfig = await invoke<AppConfig>("lock_current_aspect_ratio");
      syncHud();
    }
  });

  hudMirror.addEventListener("click", () => {
    void patchConfig((cfg) => {
      cfg.window.mirror_x = !cfg.window.mirror_x;
    });
  });

  hudClickThrough.addEventListener("click", async () => {
    currentConfig = await invoke<AppConfig>("set_click_through", { enabled: true });
    syncHud();
  });

  hudSettings.addEventListener("click", () => {
    invoke("open_settings_window").catch(() => {});
  });

  hudHide.addEventListener("click", () => {
    invoke("toggle_window_visibility").catch(() => {});
  });

  bannerAction.addEventListener("click", () => {
    const kind = currentConfig?.audio.source === "microphone" ? "microphone" : "system";
    invoke("open_audio_permission_settings", { kind }).catch(() => {});
  });

  bannerRetry.addEventListener("click", async () => {
    currentStatus = await invoke<AudioStatus>("restart_audio");
    syncHud();
    syncBanner();
  });
}

void bootstrap();
