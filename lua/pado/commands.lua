local pado = require("pado")
local project = require("pado.project")

local M = {}

local subcommands = {
  "switch",
  "starred",
  "recent",
  "files",
  "grep",
  "buffers",
  "kill-buffers",
  "related",
  "build",
  "test",
  "run",
  "exec",
  "add",
  "remove",
  "star",
  "unstar",
  "discover",
  "cleanup",
  "info",
  "root",
  "cd",
}

---@param opts { fargs: string[], bang: boolean }
function M.dispatch(opts)
  local args = opts.fargs or {}
  local sub = args[1] or "switch"
  local rest = vim.list_slice(args, 2)

  if sub == "switch" then
    local switch_opts = {}
    for _, a in ipairs(rest) do
      if a == "--starred" then
        switch_opts.starred = true
      elseif a == "--recent" then
        switch_opts.recent = true
      end
    end
    pado.switch(switch_opts)
  elseif sub == "starred" then
    pado.starred()
  elseif sub == "recent" then
    pado.recent()
  elseif sub == "files" then
    pado.files({ pattern = rest[1] })
  elseif sub == "grep" then
    pado.grep()
  elseif sub == "buffers" then
    pado.buffers()
  elseif sub == "kill-buffers" then
    pado.kill_buffers({ force = opts.bang })
  elseif sub == "related" then
    local split = rest[1]
    if split ~= "split" and split ~= "vsplit" then
      split = "edit"
    end
    pado.related({ split = split })
  elseif sub == "build" then
    pado.build(rest)
  elseif sub == "test" then
    pado.test(rest)
  elseif sub == "run" then
    pado.run(rest)
  elseif sub == "exec" then
    pado.exec(rest[1])
  elseif sub == "add" then
    pado.add(rest[1])
  elseif sub == "remove" then
    pado.remove(rest[1])
  elseif sub == "star" then
    pado.star(rest[1], false)
  elseif sub == "unstar" then
    pado.star(rest[1], true)
  elseif sub == "discover" then
    pado.discover(rest[1], tonumber(rest[2]))
  elseif sub == "cleanup" then
    pado.cleanup()
  elseif sub == "info" then
    pado.info()
  elseif sub == "root" then
    local r = pado.root(0)
    vim.notify(r and ("pado root: " .. r) or "pado: not in a project", vim.log.levels.INFO)
  elseif sub == "cd" then
    pado.cd(rest[1])
  else
    vim.notify("pado: unknown subcommand '" .. sub .. "'", vim.log.levels.ERROR)
  end
end

---@param arglead string
---@param cmdline string
---@return string[]
function M.complete(arglead, cmdline)
  local parts = vim.split(cmdline, "%s+", { trimempty = true })
  local trailing_space = cmdline:match("%s$") ~= nil

  -- Completing subcommand
  if #parts <= 1 or (#parts == 2 and not trailing_space) then
    return vim.tbl_filter(function(cmd)
      return vim.startswith(cmd, arglead)
    end, subcommands)
  end

  local sub = parts[2]
  if sub == "exec" then
    local cmds = vim.tbl_keys(project.read_pado_toml())
    table.sort(cmds)
    return vim.tbl_filter(function(c)
      return vim.startswith(c, arglead)
    end, cmds)
  elseif sub == "switch" then
    return vim.tbl_filter(function(flag)
      return vim.startswith(flag, arglead)
    end, { "--starred", "--recent" })
  elseif sub == "related" then
    return vim.tbl_filter(function(opt)
      return vim.startswith(opt, arglead)
    end, { "edit", "split", "vsplit" })
  elseif sub == "cd" then
    return vim.tbl_filter(function(opt)
      return vim.startswith(opt, arglead)
    end, { "tab", "global", "window" })
  elseif sub == "discover" or sub == "add" or sub == "remove" then
    return vim.fn.getcompletion(arglead, "dir")
  end

  return {}
end

return M
