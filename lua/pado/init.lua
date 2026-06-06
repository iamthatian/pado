local buffers = require("pado.buffers")
local cli = require("pado.cli")
local config = require("pado.config")
local picker = require("pado.picker")
local project = require("pado.project")
local related = require("pado.related")
local runner = require("pado.runner")
local ui = require("pado.ui")

local M = {}

local augroup_name = "PadoNvim"

---@param prefix string
local function setup_keymaps(prefix)
  local maps = {
    { "p", "<Plug>(PadoSwitch)", "Switch project" },
    { "s", "<Plug>(PadoStarred)", "Switch starred project" },
    { "r", "<Plug>(PadoRecent)", "Switch recent project" },
    { "f", "<Plug>(PadoFiles)", "Find project files" },
    { "g", "<Plug>(PadoGrep)", "Grep in project" },
    { "b", "<Plug>(PadoBuffers)", "Switch project buffers" },
    { "k", "<Plug>(PadoKillBuffers)", "Kill project buffers" },
    { "a", "<Plug>(PadoRelated)", "Jump to related/test file" },
    { "B", "<Plug>(PadoBuild)", "Build project" },
    { "t", "<Plug>(PadoTest)", "Test project" },
    { "R", "<Plug>(PadoRun)", "Run project" },
    { "x", "<Plug>(PadoExec)", "Exec .pado.toml command" },
    { "*", "<Plug>(PadoStar)", "Toggle star current project" },
    { "i", "<Plug>(PadoInfo)", "Project info" },
  }
  for _, m in ipairs(maps) do
    vim.keymap.set("n", prefix .. m[1], m[2], { desc = "Pado: " .. m[3] })
  end
end

local function setup_autocmds()
  local group = vim.api.nvim_create_augroup(augroup_name, { clear = true })

  vim.api.nvim_create_autocmd({ "DirChanged", "BufWritePost" }, {
    group = group,
    callback = function(ev)
      if ev.event == "DirChanged" or vim.fs.basename(ev.file or "") == ".pado.toml" then
        project.clear_cache()
      end
    end,
  })

  vim.api.nvim_create_autocmd("BufEnter", {
    group = group,
    callback = function(ev)
      local cfg = config.get()
      if not cfg.auto_track and not cfg.auto_cd then
        return
      end
      if vim.bo[ev.buf].buftype ~= "" then
        return
      end
      local name = vim.api.nvim_buf_get_name(ev.buf)
      if name == "" or name:match("^[%w+.-]+://") then
        return
      end

      project.detect_async(ev.buf, function(root)
        if not root then
          return
        end
        if cfg.auto_track then
          project.track(root)
        end
        if cfg.auto_cd then
          project.cd(root, cfg.cd_scope)
        end
        project.refresh_type(root)
        vim.api.nvim_exec_autocmds("User", {
          pattern = "PadoProjectDetected",
          data = { root = root, name = vim.fs.basename(root) },
        })
      end)
    end,
  })
end

---@param opts? table
function M.setup(opts)
  local cfg = config.setup(opts)
  setup_autocmds()

  if cfg.keymaps then
    local prefix = type(cfg.keymaps) == "table" and cfg.keymaps.prefix or "<leader>p"
    setup_keymaps(prefix)
  end
end

-- Navigation & Pickers
M.switch = function(opts)
  picker.projects(opts)
end

M.starred = function(opts)
  picker.projects(vim.tbl_extend("force", opts or {}, { starred = true }))
end

M.recent = function(opts)
  picker.projects(vim.tbl_extend("force", opts or {}, { recent = true }))
end

M.files = function(opts)
  picker.files(opts and opts.root or nil, opts)
end

M.grep = function(opts)
  picker.grep(opts and opts.root or nil)
end

-- Project-scoped buffers
M.buffers = function(opts)
  buffers.pick(opts and opts.root or nil)
end

M.kill_buffers = function(opts)
  return buffers.kill(opts and opts.root or nil, opts)
end

-- Related / Alternate file
M.related = function(opts)
  related.jump(opts)
end

-- Build / Test / Run / Exec
M.build = function(args, opts)
  runner.run("build", args, opts)
end

M.test = function(args, opts)
  runner.run("test", args, opts)
end

M.run = function(args, opts)
  runner.run("run", args, opts)
end

M.exec = function(name, opts)
  runner.exec(name, opts)
end

-- Project management
---@param path? string
function M.add(path)
  local target = path and vim.fn.fnamemodify(path, ":p") or project.root(0)
  if not target then
    vim.notify("pado: could not determine project root to add", vim.log.levels.WARN)
    return
  end
  cli.add(target, function(ok, err)
    if ok then
      vim.notify("pado: added " .. target, vim.log.levels.INFO)
    else
      vim.notify("pado: add failed: " .. (err or "unknown error"), vim.log.levels.ERROR)
    end
  end)
end

---@param path? string
function M.remove(path)
  local target = path and vim.fn.fnamemodify(path, ":p") or project.root(0)
  if not target then
    vim.notify("pado: could not determine project root to remove", vim.log.levels.WARN)
    return
  end
  cli.remove(target, function(ok, err)
    if ok then
      vim.notify("pado: removed " .. target, vim.log.levels.INFO)
    else
      vim.notify("pado: remove failed: " .. (err or "unknown error"), vim.log.levels.ERROR)
    end
  end)
end

---@param path? string
---@param unstar? boolean
function M.star(path, unstar)
  local target = path and vim.fn.fnamemodify(path, ":p") or project.root(0)
  if not target then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end
  cli.star(target, unstar, function(ok, stdout, err)
    if ok then
      vim.notify(stdout ~= "" and ("pado: " .. stdout) or ("pado: updated star for " .. vim.fs.basename(target)), vim.log.levels.INFO)
    else
      vim.notify("pado: star failed: " .. (err or "unknown error"), vim.log.levels.ERROR)
    end
  end)
end

---@param dir? string
---@param depth? integer
function M.discover(dir, depth)
  local function run_discover(target)
    if not target or target == "" then
      return
    end
    local expanded = vim.fn.expand(target)
    vim.notify("pado: discovering projects in " .. expanded .. "...", vim.log.levels.INFO)
    cli.discover(expanded, depth or 3, function(ok, stdout, err)
      if ok then
        local summary = vim.trim(stdout)
        vim.notify(summary ~= "" and summary or ("pado: discovery complete in " .. expanded), vim.log.levels.INFO)
      else
        vim.notify("pado: discover failed: " .. (err or "unknown error"), vim.log.levels.ERROR)
      end
    end)
  end

  if dir and dir ~= "" then
    run_discover(dir)
  else
    vim.ui.input({ prompt = "Discover projects in directory: ", completion = "dir" }, run_discover)
  end
end

function M.cleanup()
  cli.cleanup(function(ok, stdout, err)
    if ok then
      local msg = vim.trim(stdout)
      vim.notify(msg ~= "" and ("pado: " .. msg) or "pado: cleanup complete", vim.log.levels.INFO)
    else
      vim.notify("pado: cleanup failed: " .. (err or "unknown error"), vim.log.levels.ERROR)
    end
  end)
end

-- Info, root, cd, statusline
M.info = function(root)
  ui.info(root)
end

M.root = function(buf_or_path, opts)
  return project.root(buf_or_path, opts)
end

---@param scope? "tab"|"global"|"window"
function M.cd(scope)
  local root = project.root(0)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end
  project.cd(root, scope or config.get().cd_scope)
  if config.get().notify then
    vim.notify("pado: cwd -> " .. root, vim.log.levels.INFO)
  end
end

---Lightweight statusline component (works cleanly with lualine or native statusline).
---@return string
function M.statusline()
  local root = project.active()
  if not root then
    return ""
  end
  local name = vim.fs.basename(root)
  local ptype = project.cached_type(root)
  if ptype and ptype ~= "" and ptype ~= "unknown" then
    return string.format("%s (%s)", name, ptype)
  end
  return name
end

return M
