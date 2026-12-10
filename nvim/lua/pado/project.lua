local cli = require("pado.cli")
local config = require("pado.config")

local M = {}

---@type table<string, string>
local dir_root_cache = {}
---@type table<string, boolean>
local tracked_session = {}
---@type table<string, string>
local type_cache = {}
---@type string|nil
local active_root = nil

---@param path? string
---@return string|nil
local function normalize(path)
  if not path or path == "" then
    return nil
  end
  local real = vim.uv.fs_realpath(path) or path
  return vim.fs.normalize(real)
end

---@param buf? integer
---@return string
function M.buf_dir(buf)
  buf = (buf == nil or buf == 0) and vim.api.nvim_get_current_buf() or buf
  if vim.api.nvim_buf_is_valid(buf) then
    local name = vim.api.nvim_buf_get_name(buf)
    if name ~= "" then
      -- Handle oil:// buffers gracefully
      if name:match("^oil://") then
        local oil_dir = name:gsub("^oil://", "")
        local norm = normalize(oil_dir)
        if norm then
          return norm
        end
      end
      if not name:match("^[%w+.-]+://") then
        local dir = vim.fs.dirname(name)
        local norm = normalize(dir)
        if norm then
          return norm
        end
      end
    end
  end
  return normalize(vim.uv.cwd()) or vim.uv.cwd()
end

---Pure-Lua root detection using vim.fs.root (instant, zero subprocess overhead).
---@param start_dir string
---@return string|nil
function M.detect_lua(start_dir)
  local markers = config.get().root_markers
  local found = vim.fs.root(start_dir, markers)
  return found and normalize(found) or nil
end

---Resolve the project root for a buffer or directory path.
---@param buf_or_path? integer|string
---@param opts? { workspace?: boolean, use_cli?: boolean, fallback_cwd?: boolean }
---@return string|nil
function M.root(buf_or_path, opts)
  opts = opts or {}
  local cfg = config.get()
  local workspace = opts.workspace ~= nil and opts.workspace or cfg.workspace

  local start_dir
  if type(buf_or_path) == "string" then
    local st = vim.uv.fs_stat(buf_or_path)
    start_dir = (st and st.type == "directory") and normalize(buf_or_path) or normalize(vim.fs.dirname(buf_or_path))
  else
    start_dir = M.buf_dir(buf_or_path)
  end
  if not start_dir then
    return opts.fallback_cwd and normalize(vim.uv.cwd()) or nil
  end

  local cache_key = (workspace and "w:" or "p:") .. start_dir
  if dir_root_cache[cache_key] then
    return dir_root_cache[cache_key]
  end

  local detected = nil
  if (opts.use_cli or workspace) and cli.is_available() then
    detected = cli.root_sync(start_dir, workspace)
    if detected then
      detected = normalize(detected)
    end
  end

  if not detected then
    detected = M.detect_lua(start_dir)
  end

  if not detected and not opts.use_cli and cli.is_available() then
    detected = cli.root_sync(start_dir, workspace)
    if detected then
      detected = normalize(detected)
    end
  end

  if detected then
    dir_root_cache[cache_key] = detected
    active_root = detected
    return detected
  end

  if opts.fallback_cwd ~= false then
    return normalize(vim.uv.cwd())
  end
  return nil
end

---Async root detection (prefers pado CLI when available, falls back to vim.fs.root).
---@param buf? integer
---@param cb fun(root?: string)
function M.detect_async(buf, cb)
  local start_dir = M.buf_dir(buf)
  local cfg = config.get()
  local cache_key = (cfg.workspace and "w:" or "p:") .. start_dir
  if dir_root_cache[cache_key] then
    cb(dir_root_cache[cache_key])
    return
  end

  if cli.is_available() then
    cli.root(start_dir, cfg.workspace, function(r)
      local resolved = r and normalize(r) or M.detect_lua(start_dir)
      if resolved then
        dir_root_cache[cache_key] = resolved
        active_root = resolved
      end
      cb(resolved)
    end)
  else
    local resolved = M.detect_lua(start_dir)
    if resolved then
      dir_root_cache[cache_key] = resolved
      active_root = resolved
    end
    vim.schedule(function()
      cb(resolved)
    end)
  end
end

function M.clear_cache()
  dir_root_cache = {}
  type_cache = {}
end

---@return string|nil
function M.active()
  return active_root or M.root(0, { fallback_cwd = false })
end

---@param root string
---@return string|nil
function M.cached_type(root)
  return type_cache[root]
end

---@param root string
---@param cb? fun(ptype?: string)
function M.refresh_type(root, cb)
  if type_cache[root] then
    if cb then
      cb(type_cache[root])
    end
    return
  end
  if cli.is_available() then
    cli.project_type(root, function(ptype)
      if ptype and ptype ~= "" then
        type_cache[root] = ptype
      end
      if cb then
        cb(type_cache[root])
      end
    end)
  elseif cb then
    cb(nil)
  end
end

---Resolve project commands using `pado actions --format json` when available,
---falling back to lightweight `.pado.toml` parsing if the CLI is absent.
---@param root? string
---@return table<string, string>
function M.read_pado_toml(root)
  root = root or M.root(0, { fallback_cwd = false })
  if not root then
    return {}
  end

  if cli.is_available() then
    local resolved = cli.actions_sync(root)
    if #resolved > 0 then
      local commands = {}
      for _, item in ipairs(resolved) do
        if type(item.name) == "string" and type(item.command) == "string" and item.source == ".pado.toml" then
          commands[item.name] = item.command
        end
      end
      return commands
    end
  end

  local path = vim.fs.joinpath(root, ".pado.toml")
  if vim.fn.filereadable(path) ~= 1 then
    return {}
  end

  local commands = {}
  local in_commands = false
  for _, line in ipairs(vim.fn.readfile(path)) do
    local stripped = vim.trim(line)
    if stripped == "" or stripped:sub(1, 1) == "#" then
      -- skip comments/blank lines
    elseif stripped:match("^%[.+%]$") then
      in_commands = (stripped == "[commands]")
    elseif in_commands then
      local key, val = stripped:match("^([%w_%-]+)%s*=%s*(.+)$")
      if key and val then
        val = vim.trim(val)
        -- Strip matching quotes
        local q = val:sub(1, 1)
        if (q == '"' or q == "'") and val:sub(-1) == q then
          val = val:sub(2, -2)
        end
        commands[key] = val
      end
    end
  end
  return commands
end

---Change Neovim directory according to scope.
---@param dir string
---@param scope? "tab"|"global"|"window"|"none"
function M.cd(dir, scope)
  scope = scope or config.get().cd_scope
  if scope == "none" or not dir or dir == "" then
    return
  end
  local escaped = vim.fn.fnameescape(dir)
  if scope == "tab" then
    vim.cmd("tcd " .. escaped)
  elseif scope == "window" then
    vim.cmd("lcd " .. escaped)
  elseif scope == "global" then
    vim.cmd("cd " .. escaped)
  end
end

---Record a project access in pado's shared frecency database (once per root unless forced).
---@param root string
---@param force? boolean
function M.track(root, force)
  if not root or root == "" or not cli.is_available() then
    return
  end
  if not force and tracked_session[root] then
    return
  end
  tracked_session[root] = true
  cli.add(root)
end

---Switch to a project: cd, bump frecency, fire User autocmd, and run `on_switch` action.
---@param project PadoProject|string
---@param opts? { on_switch?: any, cd_scope?: string }
function M.switch_to(project, opts)
  opts = opts or {}
  local cfg = config.get()

  ---@type PadoProject
  local proj
  if type(project) == "string" then
    local norm = normalize(project) or project
    proj = {
      path = norm,
      name = vim.fs.basename(norm),
      type = type_cache[norm] or "unknown",
    }
  else
    proj = project
    proj.path = normalize(proj.path) or proj.path
  end

  if vim.fn.isdirectory(proj.path) ~= 1 then
    if cfg.notify then
      vim.notify("pado: directory does not exist: " .. proj.path, vim.log.levels.WARN)
    end
    return
  end

  active_root = proj.path
  if proj.type and proj.type ~= "" and proj.type ~= "unknown" then
    type_cache[proj.path] = proj.type
  end

  M.cd(proj.path, opts.cd_scope or cfg.cd_scope)
  M.track(proj.path, true)

  vim.api.nvim_exec_autocmds("User", {
    pattern = "PadoProjectSwitched",
    data = proj,
  })

  local action = opts.on_switch ~= nil and opts.on_switch or cfg.on_switch
  if type(action) == "function" then
    action(proj)
  elseif action == "files" then
    require("pado.picker").files(proj.path)
  elseif action == "oil" then
    local ok_oil, oil = pcall(require, "oil")
    if ok_oil then
      oil.open(proj.path)
    else
      vim.cmd("edit " .. vim.fn.fnameescape(proj.path))
    end
  elseif action == "netrw" then
    vim.cmd("Explore " .. vim.fn.fnameescape(proj.path))
  elseif action == "none" then
    if cfg.notify then
      vim.notify(string.format("pado: switched to %s (%s)", proj.name, proj.path), vim.log.levels.INFO)
    end
  end
end

return M
