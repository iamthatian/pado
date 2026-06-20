local buffers = require("pado.buffers")
local cli = require("pado.cli")
local project = require("pado.project")

local M = {}

---@param lines string[]
---@param title string
local function open_float(lines, title)
  local buf = vim.api.nvim_create_buf(false, true)
  vim.api.nvim_buf_set_lines(buf, 0, -1, false, lines)
  vim.bo[buf].modifiable = false
  vim.bo[buf].bufhidden = "wipe"
  vim.bo[buf].filetype = "markdown"

  local max_w = 48
  for _, l in ipairs(lines) do
    max_w = math.max(max_w, vim.fn.strdisplaywidth(l) + 4)
  end
  local width = math.min(max_w, math.floor(vim.o.columns * 0.8))
  local height = math.min(#lines + 2, math.floor(vim.o.lines * 0.75))

  local win = vim.api.nvim_open_win(buf, true, {
    relative = "editor",
    width = width,
    height = height,
    row = math.floor((vim.o.lines - height) / 2),
    col = math.floor((vim.o.columns - width) / 2),
    style = "minimal",
    border = "rounded",
    title = " " .. title .. " ",
    title_pos = "center",
  })

  local close = function()
    if vim.api.nvim_win_is_valid(win) then
      vim.api.nvim_win_close(win, true)
    end
  end
  vim.keymap.set("n", "q", close, { buffer = buf, nowait = true })
  vim.keymap.set("n", "<Esc>", close, { buffer = buf, nowait = true })
end

---Show a floating project overview (root, type, .pado.toml commands, buffers, padofetch).
---@param root? string
function M.info(root)
  root = root or project.root(0)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end

  local name = vim.fs.basename(root)
  local commands = project.read_pado_toml(root)
  local bufs = buffers.list(root)

  local function render(ptype, fetch_out)
    local lines = {
      "# " .. name,
      "",
      "- **Root**: `" .. root .. "`",
      "- **Type**: " .. (ptype or project.cached_type(root) or "unknown"),
      "- **Open Buffers**: " .. tostring(#bufs),
    }

    local cmd_names = vim.tbl_keys(commands)
    table.sort(cmd_names)
    if #cmd_names > 0 then
      lines[#lines + 1] = ""
      lines[#lines + 1] = "## .pado.toml Commands"
      for _, k in ipairs(cmd_names) do
        lines[#lines + 1] = string.format("- `%s`: `%s`", k, commands[k])
      end
    end

    if fetch_out and vim.trim(fetch_out) ~= "" then
      lines[#lines + 1] = ""
      lines[#lines + 1] = "## padofetch"
      lines[#lines + 1] = "```"
      for _, l in ipairs(vim.split(vim.trim(fetch_out), "\n")) do
        lines[#lines + 1] = l
      end
      lines[#lines + 1] = "```"
    end

    open_float(lines, "Pado: " .. name)
  end

  project.refresh_type(root, function(ptype)
    if cli.padofetch_bin() then
      cli.fetch_info(root, function(ok, out)
        render(ptype, ok and out or nil)
      end)
    else
      render(ptype, nil)
    end
  end)
end

return M
