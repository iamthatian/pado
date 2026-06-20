local project = require("pado.project")

local M = {}

---@class PadoBufferEntry
---@field bufnr integer
---@field name string
---@field relpath string
---@field modified boolean
---@field current boolean

---@param root? string
---@return PadoBufferEntry[], string|nil
function M.list(root)
  root = root or project.root(0)
  if not root then
    return {}, nil
  end
  local prefix = root:sub(-1) == "/" and root or (root .. "/")
  local cur_buf = vim.api.nvim_get_current_buf()
  ---@type PadoBufferEntry[]
  local entries = {}

  for _, bufnr in ipairs(vim.api.nvim_list_bufs()) do
    if vim.api.nvim_buf_is_valid(bufnr) and vim.bo[bufnr].buflisted then
      local raw = vim.api.nvim_buf_get_name(bufnr)
      if raw ~= "" and not raw:match("^[%w+.-]+://") then
        local norm = vim.fs.normalize(vim.uv.fs_realpath(raw) or raw)
        if norm == root or norm:sub(1, #prefix) == prefix then
          local rel = norm == root and "." or norm:sub(#prefix + 1)
          entries[#entries + 1] = {
            bufnr = bufnr,
            name = norm,
            relpath = rel,
            modified = vim.bo[bufnr].modified,
            current = bufnr == cur_buf,
          }
        end
      end
    end
  end

  table.sort(entries, function(a, b)
    if a.current ~= b.current then
      return not a.current
    end
    return a.relpath < b.relpath
  end)

  return entries, root
end

---Pick an open buffer belonging to the current project.
---@param root? string
function M.pick(root)
  local entries, resolved = M.list(root)
  if not resolved or #entries == 0 then
    vim.notify("pado: no open buffers in current project", vim.log.levels.INFO)
    return
  end

  vim.ui.select(entries, {
    prompt = "Project buffers (" .. vim.fs.basename(resolved) .. "):",
    format_item = function(item)
      local cur = item.current and "%" or " "
      local mod = item.modified and " [+]" or ""
      return string.format("%s %3d  %s%s", cur, item.bufnr, item.relpath, mod)
    end,
  }, function(choice)
    if choice and vim.api.nvim_buf_is_valid(choice.bufnr) then
      vim.api.nvim_set_current_buf(choice.bufnr)
    end
  end)
end

---Close all buffers belonging to the current project (like projectile-kill-buffers).
---@param root? string
---@param opts? { force?: boolean }
---@return integer closed_count
function M.kill(root, opts)
  opts = opts or {}
  local entries, resolved = M.list(root)
  if not resolved or #entries == 0 then
    vim.notify("pado: no open buffers in current project", vim.log.levels.INFO)
    return 0
  end

  local closed = 0
  local skipped = 0
  for _, entry in ipairs(entries) do
    if entry.modified and not opts.force then
      skipped = skipped + 1
    else
      local ok = pcall(vim.api.nvim_buf_delete, entry.bufnr, { force = opts.force == true })
      if ok then
        closed = closed + 1
      end
    end
  end

  local msg = string.format("pado: closed %d project buffer(s)", closed)
  if skipped > 0 then
    msg = msg .. string.format(" (skipped %d modified)", skipped)
  end
  vim.notify(msg, vim.log.levels.INFO)
  return closed
end

return M
