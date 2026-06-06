---@class PadoRunnerFloatConfig
---@field width number
---@field height number
---@field border string|string[]

---@class PadoRunnerConfig
---@field mode "split"|"float"|"quickfix"
---@field split string
---@field float PadoRunnerFloatConfig
---@field close_on_success boolean
---@field focus boolean

---@class PadoRelatedRule
---@field pattern string
---@field target string|string[]

---@class PadoRelatedConfig
---@field custom_rules PadoRelatedRule[]

---@class PadoKeymapsConfig
---@field prefix? string

---@class PadoConfig
---@field bin string
---@field padofetch_bin string
---@field picker "auto"|"fzf-lua"|"snacks"|"telescope"|"mini.pick"|"select"
---@field cd_scope "tab"|"global"|"window"|"none"
---@field auto_cd boolean
---@field auto_track boolean
---@field workspace boolean
---@field on_switch "files"|"oil"|"netrw"|"none"|fun(project: PadoProject)
---@field root_markers string[]
---@field runner PadoRunnerConfig
---@field related PadoRelatedConfig
---@field keymaps boolean|PadoKeymapsConfig
---@field notify boolean

local M = {}

---@type PadoConfig
M.defaults = {
  bin = "pado",
  padofetch_bin = "padofetch",
  picker = "auto",
  cd_scope = "tab",
  auto_cd = false,
  auto_track = true,
  workspace = false,
  on_switch = "files",
  root_markers = {
    ".pado.toml",
    ".git",
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "go.mod",
    "CMakeLists.txt",
    "Makefile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "Package.swift",
    "build.zig",
    "flake.nix",
    "mix.exs",
    "dune-project",
    "stack.yaml",
    "cabal.project",
  },
  runner = {
    mode = "split",
    split = "botright 15split",
    float = {
      width = 0.82,
      height = 0.72,
      border = "rounded",
    },
    close_on_success = false,
    focus = true,
  },
  related = {
    custom_rules = {},
  },
  keymaps = false,
  notify = true,
}

---@type PadoConfig
M.options = vim.deepcopy(M.defaults)

---@param opts? table
---@return PadoConfig
function M.setup(opts)
  M.options = vim.tbl_deep_extend("force", {}, M.defaults, opts or {})
  return M.options
end

---@return PadoConfig
function M.get()
  return M.options
end

return M
