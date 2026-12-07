-- Optional helper script to export player minifaces from EA SPORTS FC 27.
-- Uses %LOCALAPPDATA%/ChatFC27/heads/ by default so no developer paths are required.

if LE_GAME_MODULE_NAME ~= 'FC27.exe' then return 0 end

local function log(msg)
    if type(Log) == "function" then
        pcall(Log, "[ChatFC27 Heads] " .. tostring(msg), 1)
    end
    print("[ChatFC27 Heads] " .. tostring(msg))
end

local local_app_data = os.getenv("LOCALAPPDATA")
if not local_app_data or local_app_data == "" then
    log("LOCALAPPDATA indisponivel; abortando exportacao.")
    return 0
end

local heads_root = os.getenv("CHATFC27_HEADS_DIR") or (local_app_data .. "/ChatFC27/heads")
local out_dir = heads_root .. "/dds/"
local squad_path = os.getenv("CHATFC27_SQUAD_JSON") or (local_app_data .. "/ChatFC27/live/squad_players.json")
local manifest_path = heads_root .. "/export_manifest.json"
local json = require("imports/external/json")

log("Iniciando exportacao de fotos de jogadores...")

local squad_file = io.open(squad_path, "rb")
local squad_players = {}

if squad_file then
    local content = squad_file:read("*a")
    squad_file:close()
    local ok, parsed = pcall(json.decode, content)
    if ok and type(parsed) == "table" then
        squad_players = parsed
        log("Carregados " .. #squad_players .. " jogadores de squad_players.json")
    end
end

-- Se estamos no Modo Carreira, também lemos diretamente os jogadores vinculados ao time
local player_ids_map = {}
for _, p in ipairs(squad_players) do
    player_ids_map[p.id] = { id = p.id, real_id = p.real_id or (p.id - 1), name = p.name }
end

if type(IsInCM) == "function" and IsInCM() and LE and LE.db then
    local user_team = type(GetUserTeamID) == "function" and GetUserTeamID() or nil
    if user_team then
        log("Time do usuario no Modo Carreira: " .. tostring(user_team))
        local links = LE.db:GetTable("teamplayerlinks")
        if links and links.written_records > 0 then
            local rec = links:GetFirstRecord()
            while rec > 0 do
                local tid = links:GetRecordFieldValue(rec, "teamid")
                local pid = links:GetRecordFieldValue(rec, "playerid")
                if tid == user_team and pid > 0 then
                    -- No Live Editor / FC 27, playerid na tabela players é real_id ou real_id+1
                    local chat_id = pid + 1
                    if not player_ids_map[chat_id] then
                        player_ids_map[chat_id] = { id = chat_id, real_id = pid, name = "Player " .. tostring(pid) }
                    end
                end
                rec = links:GetNextValidRecord()
            end
        end
    end
end

local exported_count = 0
local attempted_count = 0
local results = {}

for pid, pdata in pairs(player_ids_map) do
    attempted_count = attempted_count + 1
    local rid = pdata.real_id or (pid - 1)
    local out_path = out_dir .. tostring(pid) .. ".dds"
    local out_path_real = out_dir .. "p" .. tostring(rid) .. ".dds"

    local candidates = {
        "data/ui/imgAssets/heads/p" .. tostring(rid) .. ".DDS",
        "data/ui/imgAssets/heads/p" .. tostring(rid) .. ".dds",
        "data/ui/imgAssets/heads/p" .. tostring(pid) .. ".DDS",
        "data/ui/imgAssets/heads/p" .. tostring(pid) .. ".dds",
        "data/ui/imgAssets/youthheads/p" .. tostring(rid) .. ".dds",
        "data/ui/imgAssets/youthheads/p" .. tostring(rid) .. ".DDS",
        "data/ui/imgAssets/youthheads/p" .. tostring(pid) .. ".dds",
        "data/ui/imgAssets/youthheads/p" .. tostring(pid) .. ".DDS",
        "data/ui/imgAssets/heads_staff/heads_staff_" .. tostring(rid) .. ".dds",
        "data/ui/imgAssets/heads_staff/heads_staff_" .. tostring(pid) .. ".dds",
    }

    local found_path = nil
    for _, c in ipairs(candidates) do
        local ok, exists = pcall(LegacyFileExist, c)
        if ok and exists == true then
            found_path = c
            break
        end
    end

    if found_path then
        local exp_ok, exp_res = pcall(LegacyFileExport, found_path, out_path)
        if exp_ok then
            exported_count = exported_count + 1
            log("Exportado com sucesso: " .. pdata.name .. " (" .. pid .. ") <- " .. found_path)
            table.insert(results, { id = pid, real_id = rid, name = pdata.name, source = found_path, success = true })
            -- Exporta também como p<real_id>.dds
            pcall(LegacyFileExport, found_path, out_path_real)
        else
            log("Falha ao exportar: " .. found_path .. " (" .. tostring(exp_res) .. ")")
        end
    else
        log("Nao encontrado asset de foto para: " .. pdata.name .. " (id=" .. pid .. ", rid=" .. rid .. ")")
        table.insert(results, { id = pid, real_id = rid, name = pdata.name, success = false })
    end
end

-- Grava manifesto sem bloquear a interface do jogo
local manifest_file = io.open(manifest_path, "wb")
if manifest_file then
    manifest_file:write(json.encode(results))
    manifest_file:close()
end

log(string.format("Concluido! Exportadas %d de %d fotos para %s", exported_count, attempted_count, out_dir))

return exported_count
