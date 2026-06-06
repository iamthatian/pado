---@class PadoProject
---@field path string
---@field name string
---@field type string
---@field last_accessed? string
---@field access_count? integer
---@field starred? boolean
---@field rank? number
---@field tags? string[]
---@field score? number

local config = require("pado.config")

local M = {}

---@return string|nil
local function plugin_root()
  local src = debug.getinfo(1, "S").source
  if type(src) == "string" and src:sub(1, 1) == "@" then
    -- .../lua/pado/cli.lua -> repo root
    return vim.fs.dirname(vim.fs.dirname(vim.fs.dirname(src:sub(2))))
  end
  return nil
end

---@param name string
---@return string|nil
function M.resolve_bin(name)
  if not name or name == "" then
    return nil
  end
  if vim.fn.executable(name) == 1 then
    return name
  end

  -- During local development, fall back to cargo target binaries in the plugin repo
  local root = plugin_root()
  if root and (name == "pado" or name == "padofetch") then
    local candidates = {
      vim.fs.joinpath(root, "target", "release", name),
      vim.fs.joinpath(root, "target", "debug", name),
    }
    for _, candidate in ipairs(candidates) do
      if vim.fn.executable(candidate) == 1 then
        return candidate
      end
    end
  end

  return nil
end

---@return string|nil
function M.pado_bin()
  return M.resolve_bin(config.get().bin)
end

---@return string|nil
function M.padofetch_bin()
  return M.resolve_bin(config.get().padofetch_bin)
end

---@return boolean
function M.is_available()
  return M.pado_bin() ~= nil
end

---Parse ISO-8601 UTC timestamp like "2026-12-22T05:17:00.123456Z" into epoch seconds.
---@param iso? string
---@return integer
local function parse_iso8601(iso)
  if type(iso) ~= "string" then
    return 0
  end
  local y, m, d, H, Min, S = iso:match("^(%d+)-(%d+)-(%d+)T(%d+):(%d+):(%d+)")
  if not y then
    return 0
  end
  local t = os.time({
    year = tonumber(y),
    month = tonumber(m),
    day = tonumber(d),
    hour = tonumber(H),
    min = tonumber(Min),
    sec = tonumber(S),
  })
  return t or 0
end

---Mirror pado's zoxide-style frecency score in Lua for consistent sorting.
---@param p PadoProject
---@param now_epoch integer
---@return number
local function compute_frecency(p, now_epoch)
  local base_rank = (p.rank and p.rank > 0) and p.rank or math.max(p.access_count or 1, 1)
  local last = parse_iso8601(p.last_accessed)
  local age = math.max(0, now_epoch - last)
  local recency
  if age < 3600 then
    recency = 4.0
  elseif age < 86400 then
    recency = 2.0
  elseif age < 604800 then
    recency = 0.5
  else
    recency = 0.25
  end
  local star_bonus = p.starred and 1.5 or 1.0
  return base_rank * recency * star_bonus
end

---@param args string[]
---@param opts? { cwd?: string, bin?: string }
---@param cb fun(ok: boolean, stdout: string, stderr: string, code: integer)
function M.run(args, opts, cb)
  opts = opts or {}
  local bin = opts.bin or M.pado_bin()
  if not bin then
    vim.schedule(function()
      cb(false, "", "pado binary not found on PATH", 127)
    end)
    return
  end

  local cmd = vim.list_extend({ bin }, args)
  vim.system(cmd, {
    cwd = opts.cwd,
    text = true,
  }, function(res)
    vim.schedule(function()
      cb(res.code == 0, res.stdout or "", res.stderr or "", res.code or 1)
    end)
  end)
end

---@param args string[]
---@param opts? { cwd?: string, bin?: string, timeout?: integer }
---@return boolean ok, string stdout, string stderr, integer code
function M.run_sync(args, opts)
  opts = opts or {}
  local bin = opts.bin or M.pado_bin()
  if not bin then
    return false, "", "pado binary not found on PATH", 127
  end

  local cmd = vim.list_extend({ bin }, args)
  local ok, res = pcall(function()
    return vim.system(cmd, {
      cwd = opts.cwd,
      text = true,
    }):wait(opts.timeout or 3000)
  end)
  if not ok or not res then
    return false, "", tostring(res), 1
  end
  return res.code == 0, res.stdout or "", res.stderr or "", res.code or 1
end

---@param opts? { starred?: boolean, project_type?: string, sort_by?: string, recent?: boolean }
---@param cb fun(projects: PadoProject[], err?: string)
function M.list(opts, cb)
  opts = opts or {}
  local args = { "list", "--json" }
  if opts.starred then
    table.insert(args, "--starred")
  end
  if opts.project_type and opts.project_type ~= "" then
    table.insert(args, "--type")
    table.insert(args, opts.project_type)
  end
  if opts.sort_by and opts.sort_by ~= "" then
    table.insert(args, "--sort-by")
    table.insert(args, opts.sort_by)
  end

  M.run(args, {}, function(ok, stdout, stderr)
    if not ok then
      cb({}, stderr ~= "" and stderr or "pado list failed")
      return
    end

    local trimmed = vim.trim(stdout)
    if trimmed == "" then
      cb({}, nil)
      return
    end

    local decoded_ok, data = pcall(vim.json.decode, trimmed)
    if not decoded_ok or type(data) ~= "table" then
      cb({}, "failed to decode pado list JSON")
      return
    end

    ---@type PadoProject[]
    local projects = {}
    if type(data.projects) == "table" then
      for _, p in pairs(data.projects) do
        if type(p) == "table" and type(p.path) == "string" then
          table.insert(projects, p)
        end
      end
    elseif vim.islist(data) then
      for _, p in ipairs(data) do
        if type(p) == "table" and type(p.path) == "string" then
          table.insert(projects, p)
        end
      end
    end

    local now = os.time()
    for _, p in ipairs(projects) do
      p.score = compute_frecency(p, now)
    end

    local sort_mode = opts.recent and "time" or opts.sort_by or "frecency"
    table.sort(projects, function(a, b)
      if sort_mode == "name" then
        return (a.name or "") < (b.name or "")
      elseif sort_mode == "time" then
        return parse_iso8601(a.last_accessed) > parse_iso8601(b.last_accessed)
      elseif sort_mode == "access" or sort_mode == "frequency" then
        local ca, cb_count = a.access_count or 0, b.access_count or 0
        if ca ~= cb_count then
          return ca > cb_count
        end
        return parse_iso8601(a.last_accessed) > parse_iso8601(b.last_accessed)
      else
        local sa, sb = a.score or 0, b.score or 0
        if sa ~= sb then
          return sa > sb
        end
        return parse_iso8601(a.last_accessed) > parse_iso8601(b.last_accessed)
      end
    end)

    cb(projects, nil)
  end)
end

---@param dir string
---@param workspace? boolean
---@param cb fun(root?: string, err?: string)
function M.root(dir, workspace, cb)
  local args = workspace and { "--workspace" } or {}
  M.run(args, { cwd = dir }, function(ok, stdout, stderr)
    if not ok then
      cb(nil, stderr)
      return
    end
    local r = vim.trim(stdout)
    cb(r ~= "" and r or nil, nil)
  end)
end

---@param dir string
---@param workspace? boolean
---@return string|nil
function M.root_sync(dir, workspace)
  local args = workspace and { "--workspace" } or {}
  local ok, stdout = M.run_sync(args, { cwd = dir, timeout = 1500 })
  if not ok then
    return nil
  end
  local r = vim.trim(stdout)
  return r ~= "" and r or nil
end

---@param path string
---@param cb? fun(ok: boolean, err?: string)
function M.add(path, cb)
  M.run({ "add", "--quiet", path }, {}, function(ok, _, stderr)
    if cb then
      cb(ok, ok and nil or stderr)
    end
  end)
end

---@param path string
---@param cb? fun(ok: boolean, err?: string)
function M.remove(path, cb)
  M.run({ "remove", path }, {}, function(ok, _, stderr)
    if cb then
      cb(ok, ok and nil or stderr)
    end
  end)
end

---@param path string
---@param unstar? boolean
---@param cb? fun(ok: boolean, stdout: string, err?: string)
function M.star(path, unstar, cb)
  local args = { "star" }
  if unstar then
    table.insert(args, "--unstar")
  end
  table.insert(args, path)
  M.run(args, {}, function(ok, stdout, stderr)
    if cb then
      cb(ok, vim.trim(stdout), ok and nil or stderr)
    end
  end)
end

---@param path string
---@param depth? integer
---@param cb fun(ok: boolean, stdout: string, err?: string)
function M.discover(path, depth, cb)
  local args = { "discover", path }
  if depth then
    table.insert(args, "--depth")
    table.insert(args, tostring(depth))
  end
  M.run(args, {}, function(ok, stdout, stderr)
    cb(ok, stdout, ok and nil or stderr)
  end)
end

---@param cb fun(ok: boolean, stdout: string, err?: string)
function M.cleanup(cb)
  M.run({ "cleanup" }, {}, function(ok, stdout, stderr)
    cb(ok, stdout, ok and nil or stderr)
  end)
end

---@param dir string
---@param cb fun(ptype?: string, err?: string)
function M.project_type(dir, cb)
  M.run({ "type" }, { cwd = dir }, function(ok, stdout, stderr)
    if not ok then
      cb(nil, stderr)
      return
    end
    cb(vim.trim(stdout), nil)
  end)
end

---@param dir string
---@param pattern? string
---@param cb fun(files: string[], err?: string)
function M.files(dir, pattern, cb)
  local args = { "files" }
  if pattern and pattern ~= "" then
    table.insert(args, "--pattern")
    table.insert(args, pattern)
  end
  M.run(args, { cwd = dir }, function(ok, stdout, stderr)
    if not ok then
      cb({}, stderr)
      return
    end
    local files = {}
    for line in stdout:gmatch("[^\r\n]+") do
      if line ~= "" then
        table.insert(files, line)
      end
    end
    cb(files, nil)
  end)
end

---@param dir string
---@param cb fun(ok: boolean, output: string, err?: string)
function M.fetch_info(dir, cb)
  local bin = M.padofetch_bin()
  if not bin then
    vim.schedule(function()
      cb(false, "", "padofetch not found")
    end)
    return
  end
  M.run({ "info", "--no-color", "--no-ascii" }, { cwd = dir, bin = bin }, function(ok, stdout, stderr)
    cb(ok, stdout, ok and nil or stderr)
  end)
end

return M
