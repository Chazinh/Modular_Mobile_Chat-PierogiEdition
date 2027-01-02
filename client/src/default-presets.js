const HIDDEN_PRESETS = new Set([
  'minimax-m31',
  'nemotron-35',
  'muse-spark-13',
  'gpt-6-2-sol',
  'deepseek-v41-flash',
  'claude-opus-5-5',
  'claude-sonnet-5-5',
  'gemini-4-argon-medium',
  'gemini-4-hydrogen',
  'glm-52',
  'kimi-k3',
  'step-5-preview',
]);

export const narrativeRouteVisible = (route) => {
  const s = String(route || '').trim();
  if (!s) return true;
  if (s.toLowerCase().startsWith('antigravity:')) return true;
  if (/(?:minimax|nemotron|muse|gpt-6\.2-sol|gpt-sol-6\.2|deepseek|claude-opus|claude-sonnet|gemini-4-argon|gemini-4-hydrogen|glm-5|kimi-k3|step-5-preview)/i.test(s)) {
    return false;
  }
  if (/^(?:opus|sonnet|argon|hydrogen|glm)$/i.test(s)) return false;
  if (/(?:^|\/)(?:opus|sonnet|argon|hydrogen|glm)(?:$|-)/i.test(s)) return false;
  return true;
};

export const narrativePresetVisible = (preset) => {
  if (String(preset?.groupRoute || '').trim().toLowerCase().startsWith('antigravity:')) {
    return true;
  }
  return !HIDDEN_PRESETS.has(preset.id)
    && narrativeRouteVisible(preset.family) && narrativeRouteVisible(preset.groupRoute);
};

export const DEFAULT_PRESETS = {
  presets: [
    // __MC_ANTIGRAVITY_PRESETS_START__
    {
      id: "gemini-helium",
      groupRoute: "antigravity:gemini-helium",
      thinkingCanDisable: true,
      thinkingDefault: true,
      selectable: true,
      label: "Gemini Helium",
      family: "gemini",
      preferredRoutes: ["antigravity:gemini-helium"],
      routes: [{ id: "antigravity:gemini-helium" }],
      efforts: ["low", "medium", "high"],
      defaultEffort: "low",
      thinking: "level",
      sampling: "default",
      available: true
    },
    {
      id: "gemini-neon",
      groupRoute: "antigravity:gemini-4-neon",
      thinkingCanDisable: true,
      thinkingDefault: true,
      selectable: true,
      label: "Gemini Neon",
      family: "gemini",
      preferredRoutes: ["antigravity:gemini-4-neon"],
      routes: [{ id: "antigravity:gemini-4-neon" }],
      efforts: ["low", "medium"],
      defaultEffort: "low",
      thinking: "level",
      sampling: "default",
      available: true
    },
    // __MC_ANTIGRAVITY_PRESETS_END__
    {
      id: "gemma-4",
      groupRoute: "colab:gemma-4-31b",
      selectable: true,
      label: "Gemma 4 31B (Colab)",
      family: "gemma",
      preferredRoutes: ["colab:gemma-4-31b", "gemma-4-31b", "Gemma4"],
      routes: [{ id: "colab:gemma-4-31b" }],
      efforts: [],
      defaultEffort: null,
      thinking: "none",
      thinkingCanDisable: false,
      thinkingDefault: false,
      sampling: "temperature",
      available: true
    }
  ]
};
