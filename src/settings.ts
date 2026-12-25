import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppConfig,
  AudioDeviceInfo,
  AudioSourceType,
  AudioStatus,
  BackgroundMode,
  BarStyle,
  ClockPosition,
  ParticleColorMode,
  ParticleGradientAxis,
  Preset,
} from "./types";

let config: AppConfig | null = null;
let presets: Preset[] = [];
let devices: AudioDeviceInfo[] = [];
let status: AudioStatus | null = null;
let pushTimer: number | null = null;
let toastTimer: number | null = null;

function $(id: string): HTMLElement {
  const el = document.getElementById(id);
  if (!el) throw new Error(`Missing element #${id}`);
  return el;
}

function showToast(msg: string): void {
  const el = $("toast");
  el.textContent = msg;
  el.hidden = false;
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    el.hidden = true;
  }, 2200);
}

function schedulePushConfig(): void {
  if (!config) return;
  if (pushTimer !== null) return;
  pushTimer = window.setTimeout(async () => {
    pushTimer = null;
    if (!config) return;
    try {
      const updated = await invoke<AppConfig>("update_config", { newConfig: config });
      config = updated;
    } catch (err) {
      showToast(`保存配置失败: ${String(err)}`);
    }
  }, 24);
}

async function pushConfigNow(): Promise<void> {
  if (!config) return;
  if (pushTimer !== null) {
    window.clearTimeout(pushTimer);
    pushTimer = null;
  }
  config = await invoke<AppConfig>("update_config", { newConfig: config });
}

function bindColorPair(
  pickerId: string,
  hexId: string,
  getter: () => string,
  setter: (val: string) => void
): () => void {
  const picker = $(pickerId) as HTMLInputElement;
  const hex = $(hexId) as HTMLInputElement;

  picker.addEventListener("input", () => {
    const val = picker.value;
    hex.value = val;
    setter(val);
    schedulePushConfig();
  });

  hex.addEventListener("input", () => {
    const raw = hex.value.trim();
    if (/^#[0-9a-fA-F]{6}$/.test(raw)) {
      picker.value = raw;
      setter(raw);
      schedulePushConfig();
    }
  });

  return () => {
    const current = getter();
    picker.value = /^#[0-9a-fA-F]{6}$/.test(current) ? current : "#22d3ee";
    hex.value = current;
  };
}

function bindRange(
  inputId: string,
  outputId: string,
  formatter: (v: number) => string,
  getter: () => number,
  setter: (v: number) => void
): () => void {
  const input = $(inputId) as HTMLInputElement;
  const out = $(outputId) as HTMLOutputElement;
  input.addEventListener("input", () => {
    const v = Number(input.value);
    out.textContent = formatter(v);
    setter(v);
    schedulePushConfig();
  });
  return () => {
    const v = getter();
    input.value = String(v);
    out.textContent = formatter(v);
  };
}

const syncCallbacks: Array<() => void> = [];

function renderPresets(): void {
  const swatchGrid = $("preset-swatch-grid");
  const listEl = $("preset-list");
  swatchGrid.innerHTML = "";
  listEl.innerHTML = "";

  presets.slice(0, 6).forEach((p) => {
    const card = document.createElement("button");
    card.type = "button";
    card.className = `swatch-card ${config?.active_preset_id === p.id ? "active" : ""}`;
    const bar = document.createElement("div");
    bar.className = "swatch-bar";
    bar.style.background =
      p.colors.background_mode === "transparent"
        ? `repeating-linear-gradient(45deg, rgba(255,255,255,0.12) 0 4px, transparent 4px 8px), linear-gradient(90deg, ${p.colors.bar_primary}, ${p.colors.bar_secondary})`
        : `linear-gradient(90deg, ${p.colors.bar_primary}, ${p.colors.bar_secondary})`;
    const label = document.createElement("span");
    label.textContent = p.name;
    card.append(bar, label);
    card.addEventListener("click", async () => {
      config = await invoke<AppConfig>("apply_preset", { presetId: p.id });
      syncAll();
      showToast(`已应用预设：${p.name}`);
    });
    swatchGrid.append(card);
  });

  presets.forEach((p) => {
    const row = document.createElement("div");
    row.className = `preset-item ${config?.active_preset_id === p.id ? "active" : ""}`;

    const info = document.createElement("div");
    info.className = "preset-info";
    const dot = document.createElement("div");
    dot.className = "preset-dot";
    dot.style.background = `linear-gradient(135deg, ${p.colors.bar_primary}, ${p.colors.bar_secondary})`;
    const name = document.createElement("span");
    name.className = "preset-name";
    name.textContent = p.name;
    const tag = document.createElement("span");
    tag.className = "preset-tag";
    tag.textContent = p.builtin ? "内置" : "自定义";
    info.append(dot, name, tag);

    const actions = document.createElement("div");
    actions.className = "preset-actions";
    const applyBtn = document.createElement("button");
    applyBtn.type = "button";
    applyBtn.className = "btn-ghost";
    applyBtn.textContent = "加载";
    applyBtn.addEventListener("click", async () => {
      config = await invoke<AppConfig>("apply_preset", { presetId: p.id });
      syncAll();
      showToast(`已还原预设：${p.name}`);
    });
    actions.append(applyBtn);

    if (!p.builtin) {
      const delBtn = document.createElement("button");
      delBtn.type = "button";
      delBtn.className = "btn-ghost";
      delBtn.textContent = "删除";
      delBtn.addEventListener("click", async () => {
        presets = await invoke<Preset[]>("delete_preset", { presetId: p.id });
        renderPresets();
        showToast(`已删除：${p.name}`);
      });
      actions.append(delBtn);
    }

    row.append(info, actions);
    listEl.append(row);
  });
}

function renderDevices(): void {
  const select = $("a-device") as HTMLSelectElement;
  select.innerHTML = "";
  const source = config?.audio.source ?? "system";

  const defaultOpt = document.createElement("option");
  defaultOpt.value = "";
  defaultOpt.textContent =
    source === "test_signal"
      ? "内置合成测试节拍"
      : source === "system"
        ? "系统默认音频输出"
        : "系统默认麦克风";
  select.append(defaultOpt);

  if (source !== "test_signal") {
    const wantLoopback = source === "system";
    devices
      .filter((d) => d.is_loopback === wantLoopback)
      .forEach((d) => {
        const opt = document.createElement("option");
        opt.value = d.id;
        opt.textContent = d.is_default ? `${d.name} [默认]` : d.name;
        select.append(opt);
      });
  }

  select.value = config?.audio.device_id ?? "";
  select.disabled = source === "test_signal";
}

function renderStatus(): void {
  const pill = $("header-status");
  const pillText = $("header-status-text");
  const badge = $("a-status-badge");
  const sr = $("a-sample-rate");
  const detail = $("a-status-detail");
  const permActions = $("a-perm-actions");

  if (!status) return;
  sr.textContent = `${status.sample_rate || 48000} Hz`;

  if (status.error) {
    pill.classList.add("error");
    pillText.textContent = "音频需处理";
    badge.className = "badge err";
    badge.textContent = status.permission_required ? "需要权限" : "异常";
    detail.textContent = status.error;
    permActions.hidden = false;
  } else {
    pill.classList.remove("error");
    const srcLabel =
      status.source === "system"
        ? "系统内录"
        : status.source === "microphone"
          ? "麦克风"
          : "测试节拍";
    pillText.textContent = status.running ? `${srcLabel}运行中` : "未启动";
    badge.className = "badge";
    badge.textContent = status.running ? (status.silent ? "待机静音" : "采集中") : "已停止";
    detail.textContent = status.active_device
      ? `当前设备：${status.active_device} · 全部本地处理，不上传。`
      : "全部音频均在本地实时处理，不录制、不上传。";
    permActions.hidden = true;
  }
}

function syncAll(): void {
  if (!config) return;
  syncCallbacks.forEach((fn) => fn());

  // Segmented buttons
  document.querySelectorAll<HTMLButtonElement>("[data-bg-mode]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.bgMode === config!.colors.background_mode);
  });
  $("bg-solid-controls").hidden = config.colors.background_mode === "transparent";

  document.querySelectorAll<HTMLButtonElement>("[data-particle-mode]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.particleMode === config!.colors.particle_color_mode);
  });
  const isSolidP = config.colors.particle_color_mode === "solid";
  $("particle-solid-controls").hidden = !isSolidP;
  $("particle-gradient-controls").hidden = isSolidP;

  document.querySelectorAll<HTMLButtonElement>("[data-bar-style]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.barStyle === config!.effects.bar_style);
  });

  document.querySelectorAll<HTMLButtonElement>("[data-audio-source]").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.audioSource === config!.audio.source);
  });

  $("bar-secondary-row").style.opacity = config.colors.bar_use_gradient ? "1" : "0.45";
  $("clock-controls").hidden = !config.clock.enabled;

  ($("c-bar-use-gradient") as HTMLInputElement).checked = config.colors.bar_use_gradient;
  ($("c-particle-axis") as HTMLSelectElement).value = config.colors.particle_gradient_axis;
  ($("clk-enabled") as HTMLInputElement).checked = config.clock.enabled;
  ($("clk-seconds") as HTMLInputElement).checked = config.clock.show_seconds;
  ($("clk-date") as HTMLInputElement).checked = config.clock.show_date;
  ($("clk-position") as HTMLSelectElement).value = config.clock.position;
  ($("a-soft-clip") as HTMLInputElement).checked = config.audio.soft_clip;
  ($("w-top") as HTMLInputElement).checked = config.window.always_on_top;
  ($("w-click-through") as HTMLInputElement).checked = config.window.click_through;
  ($("w-lock-ratio") as HTMLInputElement).checked = config.window.lock_aspect_ratio;
  ($("w-mirror-x") as HTMLInputElement).checked = config.window.mirror_x;
  ($("w-mirror-y") as HTMLInputElement).checked = config.window.mirror_y;
  ($("w-rotate-180") as HTMLInputElement).checked = config.window.rotate_180;
  ($("sc-toggle") as HTMLInputElement).value = config.shortcuts.toggle_visibility;
  ($("sc-source") as HTMLInputElement).value = config.shortcuts.switch_source;

  renderDevices();
  renderPresets();
  renderStatus();
}

function wireControls(): void {
  // Tabs
  document.querySelectorAll<HTMLButtonElement>(".tab-btn").forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.tab!;
      document.querySelectorAll<HTMLButtonElement>(".tab-btn").forEach((b) => {
        const active = b.dataset.tab === target;
        b.classList.toggle("active", active);
        b.setAttribute("aria-selected", String(active));
      });
      document.querySelectorAll<HTMLElement>(".tab-panel").forEach((p) => {
        p.classList.toggle("active", p.id === `tab-${target}`);
      });
    });
  });

  // Color pickers
  syncCallbacks.push(
    bindColorPair("c-bg-color", "c-bg-color-hex", () => config!.colors.background_color, (v) => {
      config!.colors.background_color = v;
    }),
    bindColorPair("c-bar-primary", "c-bar-primary-hex", () => config!.colors.bar_primary, (v) => {
      config!.colors.bar_primary = v;
    }),
    bindColorPair("c-bar-secondary", "c-bar-secondary-hex", () => config!.colors.bar_secondary, (v) => {
      config!.colors.bar_secondary = v;
    }),
    bindColorPair("c-bar-peak", "c-bar-peak-hex", () => config!.colors.bar_peak_highlight, (v) => {
      config!.colors.bar_peak_highlight = v;
    }),
    bindColorPair("c-particle-solid", "c-particle-solid-hex", () => config!.colors.particle_color, (v) => {
      config!.colors.particle_color = v;
    }),
    bindColorPair("c-particle-start", "c-particle-start-hex", () => config!.colors.particle_gradient_start, (v) => {
      config!.colors.particle_gradient_start = v;
    }),
    bindColorPair("c-particle-end", "c-particle-end-hex", () => config!.colors.particle_gradient_end, (v) => {
      config!.colors.particle_gradient_end = v;
    }),
    bindColorPair("clk-color", "clk-color-hex", () => config!.clock.color, (v) => {
      config!.clock.color = v;
    })
  );

  // Ranges
  syncCallbacks.push(
    bindRange("c-bg-opacity", "o-bg-opacity", (v) => `${Math.round(v * 100)}%`, () => config!.colors.background_opacity, (v) => {
      config!.colors.background_opacity = v;
    }),
    bindRange("e-glow", "o-glow", (v) => `${Math.round(v * 100)}%`, () => config!.effects.glow_intensity, (v) => {
      config!.effects.glow_intensity = v;
    }),
    bindRange("e-bar-count", "o-bar-count", (v) => `${Math.round(v)} 根`, () => config!.effects.bar_count, (v) => {
      config!.effects.bar_count = Math.round(v);
    }),
    bindRange("e-bar-width", "o-bar-width", (v) => `${Math.round(v * 100)}%`, () => config!.effects.bar_width_ratio, (v) => {
      config!.effects.bar_width_ratio = v;
    }),
    bindRange("e-decay", "o-decay", (v) => `${v.toFixed(2)}×`, () => config!.effects.decay_speed, (v) => {
      config!.effects.decay_speed = v;
    }),
    bindRange("e-p-count", "o-p-count", (v) => `${Math.round(v)} 颗`, () => config!.effects.particle_count, (v) => {
      config!.effects.particle_count = Math.round(v);
    }),
    bindRange("e-p-speed", "o-p-speed", (v) => `${v.toFixed(2)}×`, () => config!.effects.particle_speed, (v) => {
      config!.effects.particle_speed = v;
    }),
    bindRange("e-p-life", "o-p-life", (v) => `${v.toFixed(2)} s`, () => config!.effects.particle_lifetime, (v) => {
      config!.effects.particle_lifetime = v;
    }),
    bindRange("clk-scale", "o-clk-scale", (v) => `${v.toFixed(2)}×`, () => config!.clock.scale, (v) => {
      config!.clock.scale = v;
    }),
    bindRange("clk-opacity", "o-clk-opacity", (v) => `${Math.round(v * 100)}%`, () => config!.clock.opacity, (v) => {
      config!.clock.opacity = v;
    }),
    bindRange("a-gain", "o-gain", (v) => `${v.toFixed(2)}×`, () => config!.audio.gain, (v) => {
      config!.audio.gain = v;
    }),
    bindRange("a-smoothing", "o-smoothing", (v) => `${Math.round(v * 100)}%`, () => config!.audio.smoothing, (v) => {
      config!.audio.smoothing = v;
    }),
    bindRange("a-noise-floor", "o-noise-floor", (v) => `${(v * 100).toFixed(1)}%`, () => config!.audio.noise_floor, (v) => {
      config!.audio.noise_floor = v;
    })
  );

  // Segmented controls
  document.querySelectorAll<HTMLButtonElement>("[data-bg-mode]").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!config) return;
      config.colors.background_mode = btn.dataset.bgMode as BackgroundMode;
      syncAll();
      void pushConfigNow();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-particle-mode]").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!config) return;
      config.colors.particle_color_mode = btn.dataset.particleMode as ParticleColorMode;
      syncAll();
      void pushConfigNow();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-bar-style]").forEach((btn) => {
    btn.addEventListener("click", () => {
      if (!config) return;
      config.effects.bar_style = btn.dataset.barStyle as BarStyle;
      syncAll();
      void pushConfigNow();
    });
  });

  document.querySelectorAll<HTMLButtonElement>("[data-audio-source]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      if (!config) return;
      const src = btn.dataset.audioSource as AudioSourceType;
      config.audio.source = src;
      config.audio.device_id = null;
      await pushConfigNow();
      status = await invoke<AudioStatus>("get_audio_status");
      syncAll();
    });
  });

  // Switches & selects
  const wireCheck = (id: string, fn: (checked: boolean) => void) => {
    ($(id) as HTMLInputElement).addEventListener("change", (e) => {
      if (!config) return;
      fn((e.target as HTMLInputElement).checked);
      syncAll();
      void pushConfigNow();
    });
  };

  wireCheck("c-bar-use-gradient", (c) => (config!.colors.bar_use_gradient = c));
  wireCheck("clk-enabled", (c) => (config!.clock.enabled = c));
  wireCheck("clk-seconds", (c) => (config!.clock.show_seconds = c));
  wireCheck("clk-date", (c) => (config!.clock.show_date = c));
  wireCheck("a-soft-clip", (c) => (config!.audio.soft_clip = c));
  wireCheck("w-top", (c) => (config!.window.always_on_top = c));
  wireCheck("w-click-through", (c) => (config!.window.click_through = c));
  wireCheck("w-lock-ratio", (c) => (config!.window.lock_aspect_ratio = c));
  wireCheck("w-mirror-x", (c) => (config!.window.mirror_x = c));
  wireCheck("w-mirror-y", (c) => (config!.window.mirror_y = c));
  wireCheck("w-rotate-180", (c) => (config!.window.rotate_180 = c));

  ($("c-particle-axis") as HTMLSelectElement).addEventListener("change", (e) => {
    if (!config) return;
    config.colors.particle_gradient_axis = (e.target as HTMLSelectElement).value as ParticleGradientAxis;
    void pushConfigNow();
  });

  ($("clk-position") as HTMLSelectElement).addEventListener("change", (e) => {
    if (!config) return;
    config.clock.position = (e.target as HTMLSelectElement).value as ClockPosition;
    void pushConfigNow();
  });

  ($("a-device") as HTMLSelectElement).addEventListener("change", async (e) => {
    if (!config) return;
    const val = (e.target as HTMLSelectElement).value;
    config.audio.device_id = val || null;
    await pushConfigNow();
    status = await invoke<AudioStatus>("get_audio_status");
    renderStatus();
  });

  $("btn-refresh-devices").addEventListener("click", async () => {
    devices = await invoke<AudioDeviceInfo[]>("list_audio_devices");
    renderDevices();
    showToast("设备列表已刷新");
  });

  $("btn-open-perm").addEventListener("click", () => {
    const kind = config?.audio.source === "microphone" ? "microphone" : "system";
    invoke("open_audio_permission_settings", { kind }).catch(() => {});
  });

  $("btn-retry-audio").addEventListener("click", async () => {
    status = await invoke<AudioStatus>("restart_audio");
    renderStatus();
  });

  // Ratio & size presets
  document.querySelectorAll<HTMLButtonElement>("[data-ratio]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      if (!config) return;
      const ratio = Number(btn.dataset.ratio);
      config.window.lock_aspect_ratio = true;
      config.window.aspect_ratio = ratio;
      const w = config.window.width || 960;
      const h = Math.max(80, Math.round(w / ratio));
      config = await invoke<AppConfig>("set_window_size_preset", { width: w, height: h });
      syncAll();
      showToast(`已锁定比例 ${ratio}:1`);
    });
  });

  $("btn-lock-current-ratio").addEventListener("click", async () => {
    config = await invoke<AppConfig>("lock_current_aspect_ratio");
    syncAll();
    showToast(`已锁定当前比例 ${config.window.aspect_ratio}:1`);
  });

  document.querySelectorAll<HTMLButtonElement>("[data-size]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const [w, h] = btn.dataset.size!.split("x").map(Number);
      config = await invoke<AppConfig>("set_window_size_preset", { width: w, height: h });
      syncAll();
      showToast(`窗口尺寸已调整为 ${w}×${h}`);
    });
  });

  // Preset saving
  const saveCurrent = async (nameRaw: string) => {
    const name = nameRaw.trim();
    if (!name) {
      showToast("请输入预设名称");
      return;
    }
    presets = await invoke<Preset[]>("save_preset", { name, presetId: null });
    ($("preset-name-input") as HTMLInputElement).value = "";
    renderPresets();
    showToast(`已保存预设：${name}`);
  };

  $("btn-save-preset").addEventListener("click", () => {
    void saveCurrent(($("preset-name-input") as HTMLInputElement).value);
  });

  $("btn-quick-save-preset").addEventListener("click", () => {
    const name = window.prompt("保存当前配色与效果为预设，请输入名称：", "我的星光配色");
    if (name) void saveCurrent(name);
  });

  $("btn-export-preset").addEventListener("click", async () => {
    if (!config) return;
    const payload = {
      name: "导出预设",
      builtin: false,
      audio: config.audio,
      colors: config.colors,
      effects: config.effects,
      clock: config.clock,
      mirror_x: config.window.mirror_x,
      mirror_y: config.window.mirror_y,
      rotate_180: config.window.rotate_180,
    };
    try {
      await navigator.clipboard.writeText(JSON.stringify(payload, null, 2));
      showToast("预设 JSON 已复制到剪贴板");
    } catch {
      window.prompt("请复制预设 JSON：", JSON.stringify(payload));
    }
  });

  $("btn-import-preset").addEventListener("click", async () => {
    const raw = window.prompt("请粘贴导出的预设 JSON：");
    if (!raw) return;
    try {
      presets = await invoke<Preset[]>("import_preset_json", { rawJson: raw });
      renderPresets();
      showToast("预设导入成功");
    } catch (err) {
      showToast(String(err));
    }
  });

  // Autostart
  ($("sys-autostart") as HTMLInputElement).addEventListener("change", async (e) => {
    const want = (e.target as HTMLInputElement).checked;
    try {
      const actual = await invoke<boolean>("set_autostart_enabled", { enabled: want });
      ($("sys-autostart") as HTMLInputElement).checked = actual;
      showToast(actual ? "已开启开机自启" : "已关闭开机自启");
    } catch (err) {
      ($("sys-autostart") as HTMLInputElement).checked = !want;
      showToast(String(err));
    }
  });

  // Global shortcuts
  $("btn-apply-shortcuts").addEventListener("click", async () => {
    const toggleVisibility = ($("sc-toggle") as HTMLInputElement).value.trim();
    const switchSource = ($("sc-source") as HTMLInputElement).value.trim();
    try {
      config = await invoke<AppConfig>("update_shortcuts", { toggleVisibility, switchSource });
      showToast("全局快捷键已更新");
    } catch (err) {
      showToast(String(err));
    }
  });
}

async function bootstrap(): Promise<void> {
  wireControls();
  const [cfg, ps, devs, st, autoEnabled] = await Promise.all([
    invoke<AppConfig>("get_config"),
    invoke<Preset[]>("list_presets"),
    invoke<AudioDeviceInfo[]>("list_audio_devices"),
    invoke<AudioStatus>("get_audio_status"),
    invoke<boolean>("get_autostart_enabled"),
  ]);
  config = cfg;
  presets = ps;
  devices = devs;
  status = st;
  ($("sys-autostart") as HTMLInputElement).checked = autoEnabled;
  syncAll();

  await listen<AppConfig>("config-updated", (event) => {
    config = event.payload;
    syncAll();
  });

  await listen<AudioStatus>("audio-status-updated", (event) => {
    status = event.payload;
    renderStatus();
  });

  await listen<Preset[]>("presets-updated", (event) => {
    presets = event.payload;
    renderPresets();
  });
}

void bootstrap();
