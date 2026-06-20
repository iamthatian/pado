local cli = require("pado.cli")
local config = require("pado.config")
local project = require("pado.project")

local M = {}

---@param name string
---@return boolean
local function has_module(name)
  return pcall(require, name)
end

---@return "fzf-lua"|"snacks"|"telescope"|"mini.pick"|"select"
function M.detect()
  local pref = config.get().picker
  if pref and pref ~= "auto" then
    return pref
  end
  if has_module("fzf-lua") then
    return "fzf-lua"
  end
  if has_module("snacks") and _G.Snacks and _G.Snacks.picker then
    return "snacks"
  end
  if has_module("telescope.builtin") then
    return "telescope"
  end
  if has_module("mini.pick") then
    return "mini.pick"
  end
  return "select"
end

---@param path string
---@return string
local function shorten_path(path)
  local home = vim.uv.os_homedir()
  if home and path:sub(1, #home) == home then
    return "~" .. path:sub(#home + 1)
  end
  return path
end

---@param p PadoProject
---@param current_root? string
---@return string
local function format_project_line(p, current_root)
  local cur = (current_root and p.path == current_root) and "•" or " "
  local star = p.starred and "★" or " "
  local ptype = (p.type and p.type ~= "") and ("[" .. p.type .. "]") or ""
  return string.format("%s%s %-22s %-12s %s", cur, star, p.name or vim.fs.basename(p.path), ptype, shorten_path(p.path))
end

---Open the project switcher picker.
---@param opts? { starred?: boolean, recent?: boolean, project_type?: string, sort_by?: string, on_switch?: any }
function M.projects(opts)
  opts = opts or {}
  local current_root = project.active()

  cli.list(opts, function(projects, err)
    if err then
      vim.notify("pado: " .. err, vim.log.levels.ERROR)
      return
    end
    if #projects == 0 then
      vim.notify("pado: no tracked projects found. Use :Pado add or :Pado discover <dir>.", vim.log.levels.INFO)
      return
    end

    local backend = M.detect()

    if backend == "fzf-lua" then
      local fzf = require("fzf-lua")
      local lines = {}
      ---@type table<string, PadoProject>
      local by_line = {}
      for _, p in ipairs(projects) do
        local line = format_project_line(p, current_root)
        lines[#lines + 1] = line
        by_line[line] = p
      end

      local title = opts.starred and " Pado Starred Projects "
        or opts.recent and " Pado Recent Projects "
        or " Pado Projects "

      fzf.fzf_exec(lines, {
        prompt = "Projects> ",
        winopts = { title = title, title_pos = "center" },
        fzf_opts = {
          ["--header"] = "enter:switch  ctrl-g:grep  ctrl-o:dir  ctrl-s:star  ctrl-x:remove",
        },
        actions = {
          ["default"] = function(selected)
            local p = selected and by_line[selected[1]]
            if p then
              project.switch_to(p, { on_switch = opts.on_switch })
            end
          end,
          ["ctrl-g"] = function(selected)
            local p = selected and by_line[selected[1]]
            if p then
              project.switch_to(p, {
                on_switch = function(pr)
                  M.grep(pr.path)
                end,
              })
            end
          end,
          ["ctrl-o"] = function(selected)
            local p = selected and by_line[selected[1]]
            if p then
              project.switch_to(p, { on_switch = "oil" })
            end
          end,
          ["ctrl-s"] = function(selected)
            local p = selected and by_line[selected[1]]
            if p then
              cli.star(p.path, false, function(ok)
                if ok then
                  M.projects(opts)
                end
              end)
            end
          end,
          ["ctrl-x"] = function(selected)
            local p = selected and by_line[selected[1]]
            if p then
              cli.remove(p.path, function(ok)
                if ok then
                  vim.notify("pado: removed " .. p.name, vim.log.levels.INFO)
                  M.projects(opts)
                end
              end)
            end
          end,
        },
      })
      return
    end

    if backend == "snacks" and _G.Snacks and _G.Snacks.picker then
      local items = {}
      for i, p in ipairs(projects) do
        items[i] = {
          idx = i,
          text = format_project_line(p, current_root),
          file = p.path,
          project = p,
        }
      end
      _G.Snacks.picker({
        title = "Pado Projects",
        items = items,
        format = "text",
        confirm = function(picker, item)
          picker:close()
          if item and item.project then
            project.switch_to(item.project, { on_switch = opts.on_switch })
          end
        end,
      })
      return
    end

    if backend == "telescope" then
      local pickers = require("telescope.pickers")
      local finders = require("telescope.finders")
      local conf = require("telescope.config").values
      local actions = require("telescope.actions")
      local action_state = require("telescope.actions.state")

      pickers
        .new({}, {
          prompt_title = "Pado Projects",
          finder = finders.new_table({
            results = projects,
            entry_maker = function(p)
              local display = format_project_line(p, current_root)
              return {
                value = p,
                display = display,
                ordinal = (p.name or "") .. " " .. (p.type or "") .. " " .. p.path,
              }
            end,
          }),
          sorter = conf.generic_sorter({}),
          attach_mappings = function(prompt_bufnr)
            actions.select_default:replace(function()
              actions.close(prompt_bufnr)
              local sel = action_state.get_selected_entry()
              if sel and sel.value then
                project.switch_to(sel.value, { on_switch = opts.on_switch })
              end
            end)
            return true
          end,
        })
        :find()
      return
    end

    if backend == "mini.pick" then
      local mini_pick = require("mini.pick")
      mini_pick.start({
        source = {
          name = "Pado Projects",
          items = projects,
          show = function(buf_id, items, query)
            local lines = vim.tbl_map(function(p)
              return format_project_line(p, current_root)
            end, items)
            mini_pick.default_show(buf_id, lines, query)
          end,
          choose = function(item)
            if item then
              project.switch_to(item, { on_switch = opts.on_switch })
            end
          end,
        },
      })
      return
    end

    -- Universal fallback: vim.ui.select
    vim.ui.select(projects, {
      prompt = "Switch project:",
      format_item = function(p)
        return format_project_line(p, current_root)
      end,
    }, function(choice)
      if choice then
        project.switch_to(choice, { on_switch = opts.on_switch })
      end
    end)
  end)
end

---Find files in the given (or current) project root.
---@param root? string
---@param opts? { pattern?: string }
function M.files(root, opts)
  opts = opts or {}
  root = root or project.root(0)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end

  local backend = M.detect()
  if backend == "fzf-lua" then
    require("fzf-lua").files({ cwd = root })
  elseif backend == "snacks" and _G.Snacks and _G.Snacks.picker then
    _G.Snacks.picker.files({ cwd = root })
  elseif backend == "telescope" then
    require("telescope.builtin").find_files({ cwd = root })
  elseif backend == "mini.pick" then
    require("mini.pick").builtin.files(nil, { source = { cwd = root } })
  else
    cli.files(root, opts.pattern, function(files, err)
      if err or #files == 0 then
        vim.notify("pado: no files found in " .. root, vim.log.levels.INFO)
        return
      end
      vim.ui.select(files, {
        prompt = "Project files (" .. vim.fs.basename(root) .. "):",
      }, function(choice)
        if choice then
          local full = vim.fs.joinpath(root, choice)
          vim.cmd("edit " .. vim.fn.fnameescape(full))
        end
      end)
    end)
  end
end

---Live grep in the given (or current) project root.
---@param root? string
function M.grep(root)
  root = root or project.root(0)
  if not root then
    vim.notify("pado: could not determine project root", vim.log.levels.WARN)
    return
  end

  local backend = M.detect()
  if backend == "fzf-lua" then
    require("fzf-lua").live_grep({ cwd = root })
  elseif backend == "snacks" and _G.Snacks and _G.Snacks.picker then
    _G.Snacks.picker.grep({ cwd = root })
  elseif backend == "telescope" then
    require("telescope.builtin").live_grep({ cwd = root })
  elseif backend == "mini.pick" then
    require("mini.pick").builtin.grep_live(nil, { source = { cwd = root } })
  else
    vim.ui.input({ prompt = "Grep (" .. vim.fs.basename(root) .. "): " }, function(query)
      if not query or query == "" then
        return
      end
      vim.system({ "rg", "--vimgrep", "--smart-case", query }, { cwd = root, text = true }, function(res)
        vim.schedule(function()
          local lines = vim.split(res.stdout or "", "\n", { trimempty = true })
          if #lines == 0 then
            vim.notify("pado: no matches for '" .. query .. "'", vim.log.levels.INFO)
            return
          end
          vim.fn.setqflist({}, " ", {
            title = "pado grep: " .. query,
            lines = lines,
            efm = "%f:%l:%c:%m",
          })
          vim.cmd("copen")
        end)
      end)
    end)
  end
end

return M
