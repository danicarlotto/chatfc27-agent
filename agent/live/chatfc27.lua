-- ChatFC27 v3.0.2 — Zero-EXE Live Editor Bridge for EA SPORTS FC 27
-- Place in: <FC 27 Live Editor>/lua/autorun/chatfc27.lua
--
-- What this script does:
--   1. Exports your active Manager Career snapshot (club, squad, ratings) to:
--      %USERPROFILE%\Documents\ChatFC27\career-state.json
--   2. Reads optional OVR and morale consequences agreed in chat from:
--      %USERPROFILE%\Documents\ChatFC27\pending-actions.json
--      and writes a receipt to live-receipt.json.
--
-- Security & Privacy:
--   - Makes NO network connections.
--   - Does NOT modify game executables or save files on disk.
--   - Your browser (Edge/Chrome) at https://chatfc27.com/webapp reads/writes
--     Documents\ChatFC27 only after you explicitly grant folder access.

if LE_GAME_MODULE_NAME ~= 'FC27.exe' or type(LE_VERSION) ~= 'string' or not LE_VERSION:match('^v27%.%d+%.%d+$') then
    return
end
if CHATFC27_BRIDGE_V3 then
    return
end

require 'imports/career_mode/helpers'
require 'imports/career_mode/enums'
require 'imports/career_mode/consts'
local json = require 'imports/external/json'

local userProfile = os.getenv('USERPROFILE')
if type(userProfile) ~= 'string' or userProfile == '' then
    return
end
local root = userProfile:gsub('\\', '/') .. '/Documents/ChatFC27/'
local statePath = root .. 'career-state.json'
local pendingPath = root .. 'pending-actions.json'
local receiptPath = root .. 'live-receipt.json'
local targetsPath = root .. 'morale-targets.json'

local POSITIONS = {
    [0]='GK',[1]='SW',[2]='RWB',[3]='RB',[4]='RCB',[5]='CB',[6]='LCB',[7]='LB',[8]='LWB',
    [9]='RDM',[10]='CDM',[11]='LDM',[12]='RM',[13]='RCM',[14]='CM',[15]='LCM',[16]='LM',
    [17]='RAM',[18]='CAM',[19]='LAM',[20]='RF',[21]='CF',[22]='LF',[23]='RW',[24]='RS',
    [25]='ST',[26]='LS',[27]='LW'
}

local lastExportSig = nil
local lastActionNonce = nil
local sentMorale = {}
local busy = false

local function integer(v, lo, hi)
    return math.type(v) == 'integer' and v >= lo and v <= hi
end

local function hex(v, size)
    return type(v) == 'string' and #v == size and v:match('^[a-f0-9]+$') ~= nil
end

local function ensureDir()
    local probe = io.open(root .. '.probe', 'wb')
    if probe then
        probe:close()
        os.remove(root .. '.probe')
        return true
    end
    -- Create Documents\ChatFC27 using standard Windows cmd mkdir only if missing.
    local winDir = (userProfile .. '\\Documents\\ChatFC27'):gsub('"', '')
    os.execute('mkdir "' .. winDir .. '" >nul 2>nul')
    local retry = io.open(root .. '.probe', 'wb')
    if retry then
        retry:close()
        os.remove(root .. '.probe')
        return true
    end
    return false
end

local function writeAtomic(path, content)
    local tmp = path .. '.tmp'
    local f = io.open(tmp, 'wb')
    if not f then return false end
    local okW = f:write(content)
    local okC = f:close()
    if not okW or not okC then
        os.remove(tmp)
        return false
    end
    os.remove(path)
    if os.rename(tmp, path) then
        return true
    end
    os.remove(tmp)
    return false
end

local function checkedTable(name, limit, fields)
    local t = assert(LE and LE.db and LE.db:GetTable(name))
    assert(t.name == name and integer(t.written_records, 0, limit))
    for fname, spec in pairs(fields) do
        local f = assert(t.fields[fname])
        local d = assert(f.fld_desc)
        assert(f.shortname == spec[1] and f.type == spec[2] and d.depth == spec[3])
        if spec[4] then assert(d.min == spec[4]) end
    end
    return t
end

local function eachRecord(t, visit)
    local rec = t.written_records > 0 and t:GetFirstRecord() or 0
    local seen, count = {}, 0
    while type(rec) == 'number' and rec > 0 do
        assert(not seen[rec] and count < t.written_records)
        seen[rec], count = true, count + 1
        visit(rec)
        rec = t:GetNextValidRecord()
    end
    assert(rec == 0)
end

local function readSaveUid()
    local t = checkedTable('agents', 10000, {
        agentid = {'GsxF', 3, 19, 1},
        firstname = {'HdeP', 0, 640},
        surname = {'rREd', 0, 640},
        commonname = {'xnfZ', 0, 640},
    })
    local uid = nil
    eachRecord(t, function(r)
        if t:GetRecordFieldValue(r, 'agentid') == 499999 then
            if t:GetRecordFieldValue(r, 'firstname') == 'Live'
                and t:GetRecordFieldValue(r, 'surname') == 'Editor' then
                local val = t:GetRecordFieldValue(r, 'commonname')
                if hex(val, 31) then uid = val end
            end
        end
    end)
    return uid
end

local function exportCareerState()
    if type(IsInCM) ~= 'function' or IsInCM() ~= true then return end
    local team = GetUserTeamID()
    if not integer(team, 1, 200000) then return end
    local teamName = GetTeamName(team)
    if type(teamName) ~= 'string' or #teamName == 0 or #teamName > 160 then return end
    local day = GetCurrentDate()
    if type(day) ~= 'table' or not integer(day.year, 2000, 2120)
        or not integer(day.month, 1, 12) or not integer(day.day, 1, 31) then return end
    local uid = readSaveUid()

    local links = checkedTable('teamplayerlinks', 65535, {
        teamid = {'mCXg', 3, 18, -1},
        playerid = {'ykFq', 3, 19, -1},
        jerseynumber = {'JFiY', 3, 7, 1},
    })
    local jerseys, ids, count = {}, {}, 0
    eachRecord(links, function(r)
        if links:GetRecordFieldValue(r, 'teamid') == team then
            local pid = links:GetRecordFieldValue(r, 'playerid')
            local jersey = links:GetRecordFieldValue(r, 'jerseynumber')
            if integer(pid, 1, 500000) and integer(jersey, 1, 199) and not ids[pid] then
                ids[pid] = true
                jerseys[pid] = jersey
                count = count + 1
            end
        end
    end)
    if count < 1 or count > 200 then return end

    local ptable = checkedTable('players', 65535, {
        playerid = {'ykFq', 3, 19, -1},
        overallrating = {'UERs', 3, 7, 1},
    })
    local players = {}
    eachRecord(ptable, function(r)
        local pid = ptable:GetRecordFieldValue(r, 'playerid')
        if ids[pid] then
            local ovr = ptable:GetRecordFieldValue(r, 'overallrating')
            local okPot, pot = pcall(ptable.GetRecordFieldValue, ptable, r, 'potential')
            local okPos, posCode = pcall(ptable.GetRecordFieldValue, ptable, r, 'preferredposition1')
            local okName, pname = pcall(GetPlayerName, pid)
            if integer(ovr, 1, 99) then
                local row = {
                    id = pid + 1,
                    headassetid = pid,
                    name = (okName and type(pname) == 'string' and #pname > 0) and pname or nil,
                    jersey = jerseys[pid],
                    rating = ovr,
                }
                if okPot and integer(pot, 1, 99) then row.potential = pot end
                if okPos and type(posCode) == 'number' and POSITIONS[posCode] then
                    row.preferred_position = POSITIONS[posCode]
                    local alternates = {}
                    for slot = 2, 6 do
                        local okAlt, altCode = pcall(ptable.GetRecordFieldValue, ptable, r, 'preferredposition' .. slot)
                        if not (okAlt and type(altCode) == 'number' and POSITIONS[altCode]) then break end
                        alternates[#alternates + 1] = POSITIONS[altCode]
                    end
                    if #alternates > 0 then row.alternate_positions = alternates end
                end
                players[#players + 1] = row
            end
        end
    end)
    table.sort(players, function(a, b) return a.id < b.id end)
    if #players < 1 then return end

    local ratings = {}
    local okHist, hist = pcall(checkedTable, 'career_playermatchratinghistory', 2000, {
        playerid = {'ykFq', 3, 19, 0},
    })
    if okHist and hist then
        eachRecord(hist, function(r)
            local pid = hist:GetRecordFieldValue(r, 'playerid')
            local rdate = hist:GetRecordFieldValue(r, 'date')
            local rating = hist:GetRecordFieldValue(r, 'rating')
            local mins = hist:GetRecordFieldValue(r, 'minsplayed')
            if ids[pid] and integer(rdate, 20080101, 21201231)
                and integer(rating, -1, 100) and integer(mins, -1, 140) then
                ratings[#ratings + 1] = {
                    player_id = pid + 1,
                    date = rdate,
                    rating = rating,
                    minutes = mins,
                }
            end
        end)
    end

    local gameDate = string.format('%04d-%02d-%02d', day.year, day.month, day.day)
    local sigParts = { tostring(team), teamName, gameDate, tostring(uid or ''), tostring(#players), tostring(#ratings) }
    for _, p in ipairs(players) do
        sigParts[#sigParts + 1] = tostring(p.id) .. ':' .. tostring(p.rating)
    end
    local sig = table.concat(sigParts, '|')
    if sig == lastExportSig then return end

    if not ensureDir() then return end
    local payload = {
        bridge_version = 3,
        le_version = LE_VERSION,
        captured_at = os.time(),
        save_uid = uid,
        game_date = gameDate,
        club = { id = team + 2, native_team_id = team, name = teamName },
        players = players,
        ratings = ratings,
    }
    local encoded = json.encode(payload)
    if type(encoded) == 'string' and #encoded <= 1048576 then
        if writeAtomic(statePath, encoded) then
            lastExportSig = sig
        end
    end
end

local function applyPendingActions()
    if type(IsInCM) ~= 'function' or IsInCM() ~= true then return end
    local file = io.open(pendingPath, 'rb')
    if not file then return end
    local raw = file:read(65537)
    file:close()
    if not raw or #raw > 65536 then return end
    local req = json.decode(raw)
    if type(req) ~= 'table' or req.version ~= 1 or not hex(req.nonce, 32)
        or req.nonce == lastActionNonce or not integer(req.team, 1, 200000) then
        return
    end
    local now = os.time()
    if not integer(req.requested_at, now - 120, now + 10) then return end
    if GetUserTeamID() ~= req.team then return end
    local liveUid = readSaveUid()
    if req.save_uid ~= nil then
        if not hex(req.save_uid, 31) or liveUid ~= req.save_uid then return end
    elseif liveUid ~= nil then
        return
    end

    local outstanding = io.open(receiptPath, 'rb')
    if outstanding then outstanding:close(); return end

    local changes, moraleJobs, targets = {}, {}, {}
    for _, change in ipairs(req.changes or {}) do
        if integer(change.player_id, 2, 500001) and integer(change.current, 40, 99)
            and integer(change.target, 40, 99)
            and (change.target < change.current or (change.adjustment == true
                and integer(change.target - change.current, 1, 5))) then
            changes[change.player_id - 1] = change
        end
    end
    for _, job in ipairs(req.morale or {}) do
        local target = job.target == nil and 0 or job.target
        if integer(job.player_id, 2, 500001) and integer(target, 0, 100)
            and type(job.request_id) == 'string'
            and #job.request_id == 36 and job.request_id:match('^[a-f0-9%-]+$') then
            moraleJobs[job.player_id - 1] = { id = job.request_id, target = target }
        end
    end
    if not next(changes) and not next(moraleJobs) then return end

    local links = checkedTable('teamplayerlinks', 65535, {
        teamid = {'mCXg', 3, 18, -1},
        playerid = {'ykFq', 3, 19, -1},
    })
    eachRecord(links, function(r)
        local id = links:GetRecordFieldValue(r, 'playerid')
        if (changes[id] or moraleJobs[id]) and links:GetRecordFieldValue(r, 'teamid') == req.team then
            targets[id] = true
        end
    end)
    if not next(targets) then return end

    local observed = {}
    if next(changes) then
        local t = checkedTable('players', 65535, {
            playerid = {'ykFq', 3, 19, -1},
            overallrating = {'UERs', 3, 7, 1},
        })
        eachRecord(t, function(r)
            local id = t:GetRecordFieldValue(r, 'playerid')
            local change = targets[id] and changes[id] or nil
            if change then
                local current = t:GetRecordFieldValue(r, 'overallrating')
                local target = change.target
                if integer(current, target, 99) or (change.adjustment == true and current == change.current) then
                    local ok = pcall(function()
                        local dev = type(PlayerHasDevelopementPlan) == 'function' and PlayerHasDevelopementPlan(id) or false
                        if current ~= target then t:SetRecordFieldValue(r, 'overallrating', target) end
                        assert(t:GetRecordFieldValue(r, 'overallrating') == target)
                        if dev and type(PlayerSetValueInDevelopementPlan) == 'function' then
                            PlayerSetValueInDevelopementPlan(id, 'overallrating', target)
                        end
                    end)
                    if ok then
                        observed[#observed + 1] = { player_id = id + 1, rating = target }
                    end
                end
            end
        end)
    end

    local dispatched = {}
    for id, job in pairs(moraleJobs) do
        if targets[id] and type(SetPlayerMorale) == 'function' then
            if sentMorale[id] ~= job.id then
                local ok, res = pcall(SetPlayerMorale, id, job.target)
                if ok and res ~= false then sentMorale[id] = job.id end
            end
            if sentMorale[id] == job.id then
                dispatched[#dispatched + 1] = { player_id = id + 1, request_id = job.id }
            end
        end
    end

    if #observed == 0 and #dispatched == 0 then return end
    local receipt = json.encode({
        version = 1,
        nonce = req.nonce,
        team = req.team,
        save_uid = readSaveUid(),
        captured_at = os.time(),
        players = observed,
        morale = dispatched,
    })
    if writeAtomic(receiptPath, receipt) then
        lastActionNonce = req.nonce
        lastExportSig = nil -- Force fresh export with updated OVR
        LOGGER:LogInfo('CHATFC27_BRIDGE: applied live actions (' .. #observed .. ' OVR, ' .. #dispatched .. ' morale)')
    end
end

local function applyMoraleTargets()
    if type(IsInCM) ~= 'function' or IsInCM() ~= true or type(SetPlayerMorale) ~= 'function' then return end
    local file = io.open(targetsPath, 'rb')
    if not file then return end
    local raw = file:read(65537)
    file:close()
    if not raw or #raw > 65536 then return end
    local doc = json.decode(raw)
    if type(doc) ~= 'table' or doc.version ~= 1 or not integer(doc.team, 1, 200000)
        or type(doc.players) ~= 'table' or #doc.players == 0 or #doc.players > 200 then
        return
    end
    if GetUserTeamID() ~= doc.team then return end
    local liveUid = readSaveUid()
    if doc.save_uid ~= nil then
        if not hex(doc.save_uid, 31) or liveUid ~= doc.save_uid then return end
    elseif liveUid ~= nil then
        return
    end

    local wanted = {}
    for _, row in ipairs(doc.players) do
        if type(row) == 'table' and integer(row.player_id, 2, 500001) and integer(row.target, 0, 100) then
            wanted[row.player_id - 1] = row.target
        end
    end
    if not next(wanted) then return end

    local links = checkedTable('teamplayerlinks', 65535, {
        teamid = {'mCXg', 3, 18, -1},
        playerid = {'ykFq', 3, 19, -1},
    })
    local verified = {}
    eachRecord(links, function(r)
        local id = links:GetRecordFieldValue(r, 'playerid')
        if wanted[id] ~= nil and links:GetRecordFieldValue(r, 'teamid') == doc.team then
            verified[id] = wanted[id]
        end
    end)
    if IsInCM() ~= true or GetUserTeamID() ~= doc.team then return end
    local liveUidAfter = readSaveUid()
    if doc.save_uid ~= nil then
        if not hex(doc.save_uid, 31) or liveUidAfter ~= doc.save_uid then return end
    elseif liveUidAfter ~= nil then
        return
    end
    for id, target in pairs(verified) do
        pcall(SetPlayerMorale, id, target)
    end
end

function ChatFC27SyncBridge()
    if busy then return end
    busy = true
    pcall(applyMoraleTargets)
    pcall(applyPendingActions)
    pcall(exportCareerState)
    busy = false
end

CHATFC27_BRIDGE_V3 = true
local triggers = {}
for _, name in ipairs({
    'USER_MATCH_COMPLETED',
    'HOURS_PASSED',
    'DAY_PASSED',
    'ENTERED_HUB_FIRST_TIME',
    'PREPARE_FOR_SAVE',
    'POST_LOAD_PREPARE',
    'PREPARE_FOR_FIRST_SAVE',
}) do
    local id = _G['ENUM_FCEGameModesCM_EVENT_MSG_' .. name]
    if id and CONST_CM_EVENTS_NAMES[id] == name then
        triggers[id] = true
    end
end

AddEventHandler('post__CareerModeEvent', function(_, id, _, _)
    if triggers[id] then
        ChatFC27SyncBridge()
    end
end)
if type(IsInCM) == 'function' and IsInCM() == true then
    ChatFC27SyncBridge()
end
LOGGER:LogInfo('CHATFC27_BRIDGE: v3.0.2 Zero-EXE career bridge active (Documents/ChatFC27)')
