local cli = require("pado.cli")
local config = require("pado.config")
local project = require("pado.project")

local M = {}

---@type integer|nil
local last_win = nil
---@type integer|nil
local last_buf = nil

---@param title string
---@param cmd string[]
---@param root string
local function run_in_terminal(title, cmd, root)
  local rcfg = config.get().runner

  -- Reuse or close previous runner window cleanly
  if last_win and vim.api.nvim_win_is_valid(last_win) then
    pcall(vim.api.nvim_win_close, last_win, true)
  end
  if last_buf and vim.api.nvim_buf_is_valid(last_buf) then
    pcall(vim.api.nvim_buf_delete, last_buf, { force = true })
  end

  local prev_win = vim.api.nvim_get_current_win()
  local buf = vim.api.nvim_create_buf(false, true)
  local win

  if rcfg.mode == "float" then
    local width = math.floor(vim.o.columns * (rcfg.float.width or 0.82))
    local height = math.floor(vim.o.lines * (rcfg.float.height or 0.72))
    win = vim.api.nvim_open_win(buf, true, {
      relative = "editor",
      width = width,
      height = height,
      row = math.floor((vim.o.lines - height) / 2),
      col = math.floor((vim.o.columns - width) / 2),
      style = "minimal",
      border = rcfg.float.border or "rounded",
      title = " " .. title .. " ",
      title_pos = "center",
    })
  else
    vim.cmd(rcfg.split or "botright 15split")
    win = vim.api.nvim_get_current_win()
    vim.api.nvim_win_set_buf(win, buf)
  end

  last_win = win
  last_buf = buf

  vim.bo[buf].bufhidden = "wipe"
  vim.bo[buf].filetype = "pado-runner"

  vim.keymap.set("n", "q", function()
    if vim.api.nvim_win_is_valid(win) then
      vim.api.nvim_win_close(win, true)
    end
  end, { buffer = buf, nowait = true, desc = "Close pado runner" })

  vim.fn.jobstart(cmd, {
    term = true,
    cwd = root,
    on_exit = function(_, code)
      vim.schedule(function()
        if code == 0 and rcfg.close_on_success and vim.api.nvim_win_is_valid(win) then
          vim.api.nvim_win_close(win, true)
        end
        if config.get().notify then
          local level = code == 0 and vim.log.levels.INFO or vim.log.levels.ERROR
          local status = code == 0 and "succeeded" or ("failed (exit " .. code .. ")")
          vim.notify(string.format("pado: %s %s", title, status), level)
        end
      end)
    end,
  })

  if not rcfg.focus and vim.api.nvim_win_is_valid(prev_win) then
    vim.api.nvim_set_current_win(prev_win)
  end
end

---@param title string
---@param cmd string[]
---@param root string
local function run_in_quickfix(title, cmd, root)
  if config.get().notify then
    vim.notify("pado: running " .. title .. "...", vim.log.levels.INFO)
  end
  vim.system(cmd, { cwd = root, text = true }, function(res)
    vim.schedule(function()
      local combined = (res.stdout or "") .. "\n" .. (res.stderr or "")
      local lines = vim.split(combined, "\n", { trimempty = true })
      vim.fn.setqflist({}, " ", {
        title = title,
        lines = lines,
      })
      if res.code == 0 then
        vim.notify("pado: " .. title .. " succeeded", vim.log.levels.INFO)
      else
        vim.notify(string.format("pado: %s failed (exit %d)", title, res.code or 1), vim.log.levels.ERROR)
        vim.cmd("copen")
      end
    end)
  end)
end

---Run a pado build/test/run/exec action in the current project root.
---@param action "build"|"test"|"run"|"exec"
---@param extra_args? string[]
---@param opts? { root?: string, mode?: "split"|"float"|"quickfix" }
function M.run(action, extra_args, opts)
  opts = opts or {}
  local bin = cli.pado_bin()
  if not bin then
    vim.notify("pado: binary not found on PATH", vim.log.levels.ERROR)
    return
  end

  local root = opts.root or project.root(0)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end

  local cmd = { bin, action }
  if extra_args then
    vim.list_extend(cmd, extra_args)
  end

  local label = action
  if extra_args and #extra_args > 0 then
    label = label .. " " .. table.concat(extra_args, " ")
  end
  local title = string.format("%s [%s]", label, vim.fs.basename(root))

  local mode = opts.mode or config.get().runner.mode
  if mode == "quickfix" then
    run_in_quickfix(title, cmd, root)
  else
    run_in_terminal(title, cmd, root)
  end
end

---Run a custom command from `.pado.toml` (or open a picker if name is omitted).
---@param name? string
---@param opts? { root?: string, mode?: "split"|"float"|"quickfix" }
function M.exec(name, opts)
  opts = opts or {}
  local root = opts.root or project.root(0)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end

  if name and name ~= "" then
    M.run("exec", { name }, { root = root, mode = opts.mode })
    return
  end

  local commands = project.read_pado_toml(root)
  local names = vim.tbl_keys(commands)
  table.sort(names)

  if #names == 0 then
    vim.notify("pado: no [commands] defined in .pado.toml", vim.log.levels.INFO)
    return
  end

  vim.ui.select(names, {
    prompt = "Run .pado.toml command (" .. vim.fs.basename(root) .. "):",
    format_item = function(k)
      return string.format("%-14s → %s", k, commands[k])
    end,
  }, function(choice)
    if choice then
      M.run("exec", { choice }, { root = root, mode = opts.mode })
    end
  end)
end

return M
