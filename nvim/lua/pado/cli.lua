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

  -- During local development, fall back to the freshest cargo target binary in the repo
  local root = plugin_root()
  if root and (name == "pado" or name == "padofetch") then
    local repo_root = vim.fs.dirname(root)
    local candidates = {
      vim.fs.joinpath(repo_root, "target", "release", name),
      vim.fs.joinpath(repo_root, "target", "debug", name),
      vim.fs.joinpath(root, "target", "release", name),
      vim.fs.joinpath(root, "target", "debug", name),
    }
    local best, best_mtime = nil, -1
    for _, candidate in ipairs(candidates) do
      if vim.fn.executable(candidate) == 1 then
        local st = vim.uv.fs_stat(candidate)
        local mtime = (st and st.mtime and st.mtime.sec) or 0
        if mtime > best_mtime then
          best = candidate
          best_mtime = mtime
        end
      end
    end
    if best then
      return best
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

---@param opts? { starred?: boolean, project_type?: string, tag?: string, checkouts?: boolean, sort_by?: string, recent?: boolean }
---@param cb fun(projects: PadoProject[], err?: string)
function M.list(opts, cb)
  opts = opts or {}
  local args = { "list", "--format", "json" }
  if opts.starred then
    table.insert(args, "--starred")
  end
  if opts.project_type and opts.project_type ~= "" then
    table.insert(args, "--type")
    table.insert(args, opts.project_type)
  end
  if opts.tag and opts.tag ~= "" then
    table.insert(args, "--tag")
    table.insert(args, opts.tag)
  end
  if opts.checkouts then
    table.insert(args, "--checkouts")
  end
  local sort_mode = opts.recent and "time" or opts.sort_by
  if sort_mode and sort_mode ~= "" then
    table.insert(args, "--sort-by")
    table.insert(args, sort_mode)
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
    if vim.islist(data) then
      for _, p in ipairs(data) do
        if type(p) == "table" and type(p.path) == "string" then
          table.insert(projects, p)
        end
      end
    end

    cb(projects, nil)
  end)
end

---@param dir string
---@param cb fun(actions: table[], err?: string)
function M.actions(dir, cb)
  M.run({ "actions", "--format", "json" }, { cwd = dir }, function(ok, stdout, stderr)
    if not ok then
      cb({}, stderr ~= "" and stderr or "pado actions failed")
      return
    end
    local trimmed = vim.trim(stdout)
    if trimmed == "" then
      cb({}, nil)
      return
    end
    local decoded_ok, data = pcall(vim.json.decode, trimmed)
    if not decoded_ok or not vim.islist(data) then
      cb({}, "failed to decode pado actions JSON")
      return
    end
    cb(data, nil)
  end)
end

---@param dir string
---@return table[]
function M.actions_sync(dir)
  local ok, stdout = M.run_sync({ "actions", "--format", "json" }, { cwd = dir, timeout = 1500 })
  if not ok then
    return {}
  end
  local trimmed = vim.trim(stdout)
  if trimmed == "" then
    return {}
  end
  local decoded_ok, data = pcall(vim.json.decode, trimmed)
  if not decoded_ok or not vim.islist(data) then
    return {}
  end
  return data
end

---@param dir string
---@param opts? { keyword?: string, all?: boolean, tag?: string }
---@param cb fun(matches: table[], err?: string)
function M.todo(dir, opts, cb)
  opts = opts or {}
  local args = { "todo", "--format", "json" }
  if opts.keyword and opts.keyword ~= "" then
    table.insert(args, "--keyword")
    table.insert(args, opts.keyword)
  end
  if opts.all then
    table.insert(args, "--all")
  end
  if opts.tag and opts.tag ~= "" then
    table.insert(args, "--tag")
    table.insert(args, opts.tag)
  end
  M.run(args, { cwd = dir }, function(ok, stdout, stderr)
    if not ok then
      cb({}, stderr ~= "" and stderr or "pado todo failed")
      return
    end
    local trimmed = vim.trim(stdout)
    if trimmed == "" then
      cb({}, nil)
      return
    end
    local decoded_ok, data = pcall(vim.json.decode, trimmed)
    if not decoded_ok or not vim.islist(data) then
      cb({}, "failed to decode pado todo JSON")
      return
    end
    cb(data, nil)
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
