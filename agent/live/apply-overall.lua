-- Loaded automatically by the Live Editor from lua/autorun. The local agent owns the queue.
if LE_GAME_MODULE_NAME ~= 'FC27.exe' or type(LE_VERSION) ~= 'string' or not LE_VERSION:match('^v27%.%d+%.%d+$') then return end
if CHATFC27_MORALE_QUEUE then return end
local alreadyInstalled = type(ChatFC27ApplyOverall) == 'function'

require 'imports/career_mode/helpers'
require 'imports/career_mode/enums'
require 'imports/career_mode/consts'
local json = require 'imports/external/json'
local root = assert(os.getenv('LOCALAPPDATA')) .. '/ChatFC27/live/'
local responsePath = root .. 'overall-response.json'
local lastNonce, busy
local sentMorale = {}

local function integer(v, lo, hi)
    return math.type(v) == 'integer' and v >= lo and v <= hi
end

local function hex(v, size)
    return type(v) == 'string' and #v == size and v:match('^[a-f0-9]+$') ~= nil
end

local function checkedTable(name, limit, fields)
    local t = assert(LE.db:GetTable(name))
    assert(t.name == name and integer(t.written_records, 0, limit))
    for name, spec in pairs(fields) do
        local f = assert(t.fields[name])
        local d = assert(f.fld_desc)
        assert(f.shortname == spec[1] and f.type == spec[2] and d.depth == spec[3])
        if spec[4] then assert(d.min == spec[4]) end
    end
    return t
end

local function each(t, visit)
    local record = t.written_records > 0 and t:GetFirstRecord() or 0
    local seen, count = {}, 0
    while type(record) == 'number' and record > 0 do
        assert(not seen[record] and count < t.written_records)
        seen[record], count = true, count + 1
        visit(record)
        record = t:GetNextValidRecord()
    end
    assert(record == 0)
end

local function readUid()
    local t = checkedTable('agents', 10000, {
        agentid={'GsxF',3,19,1}, firstname={'HdeP',0,640},
        surname={'rREd',0,640}, commonname={'xnfZ',0,640}
    })
    local uid
    each(t, function(r)
        if t:GetRecordFieldValue(r, 'agentid') == 499999 then
            assert(not uid and t:GetRecordFieldValue(r, 'firstname') == 'Live'
                and t:GetRecordFieldValue(r, 'surname') == 'Editor')
            uid = t:GetRecordFieldValue(r, 'commonname')
            assert(hex(uid, 31))
        end
    end)
    return uid
end

local function apply()
    local file = io.open(root .. 'overall-request.json', 'rb')
    if not file then return end
    local raw = file:read(32769)
    file:close()
    if not raw or #raw > 32768 then return end
    local req = json.decode(raw)
    local morale = req.morale or {}
    local now = os.time()
    if req.version ~= 1 or not hex(req.nonce, 32) or req.nonce == lastNonce
        or not hex(req.save_uid, 31) or not integer(req.team, 1, 200000)
        or not integer(req.requested_at, now - 45, now + 2) or type(req.changes) ~= 'table'
        or type(morale) ~= 'table' or #morale > 200 or #req.changes > 200
        or (#req.changes == 0 and #morale == 0) or IsInCM() ~= true
        or GetUserTeamID() ~= req.team or readUid() ~= req.save_uid then return end

    -- Do not overwrite an outstanding receipt. The agent deletes it after delivery.
    local outstanding = io.open(responsePath, 'rb')
    if outstanding then outstanding:close(); return end

    local changes, moraleJobs, targets = {}, {}, {}
    for _, change in ipairs(req.changes) do
        assert(integer(change.player_id, 2, 500001) and integer(change.current, 40, 99)
            and integer(change.target, 40, 99) and not changes[change.player_id - 1]
            and (change.target < change.current or (change.adjustment == true
                and integer(change.target - change.current, 1, 5))))
        changes[change.player_id - 1] = change
    end
    for _, job in ipairs(morale) do
        assert(integer(job.player_id, 2, 500001) and type(job.request_id) == 'string'
            and #job.request_id == 36 and job.request_id:match('^[a-f0-9%-]+$') and not moraleJobs[job.player_id - 1])
        moraleJobs[job.player_id - 1] = job.request_id
    end
    local links = checkedTable('teamplayerlinks', 65535, {teamid={'mCXg',3,18,-1}, playerid={'ykFq',3,19,-1}})
    each(links, function(r)
        local id = links:GetRecordFieldValue(r, 'playerid')
        if (changes[id] or moraleJobs[id]) and links:GetRecordFieldValue(r, 'teamid') == req.team then
            assert(not targets[id])
            targets[id] = true
        end
    end)
    if not next(targets) then return end

    local t, rows = nil, {}
    if next(changes) then
        t = checkedTable('players', 65535, {playerid={'ykFq',3,19,-1}, overallrating={'UERs',3,7,1}})
        each(t, function(r)
            local id = t:GetRecordFieldValue(r, 'playerid')
            if targets[id] and changes[id] then assert(not rows[id]); rows[id] = r end
        end)
    end
    if IsInCM() ~= true or GetUserTeamID() ~= req.team or readUid() ~= req.save_uid then return end
    local observed = {}
    for id, row in pairs(rows) do
        local change = changes[id]
        local target = change.target
        local current = t:GetRecordFieldValue(row, 'overallrating')
        if integer(current, target, 99) or (change.adjustment == true and current == change.current) then
            local ok = pcall(function()
                local development = PlayerHasDevelopementPlan(id)
                assert(type(development) == 'boolean')
                if development then assert(type(PlayerSetValueInDevelopementPlan) == 'function') end
                if current ~= target then t:SetRecordFieldValue(row, 'overallrating', target) end
                assert(t:GetRecordFieldValue(row, 'overallrating') == target)
                if development then PlayerSetValueInDevelopementPlan(id, 'overallrating', target) end
            end)
            if ok then observed[#observed + 1] = {player_id=id+1, rating=target} end
        end
    end
    local dispatched = {}
    for id, job in pairs(moraleJobs) do
        if targets[id] and type(SetPlayerMorale) == 'function' then
            if sentMorale[id] ~= job then
                local ok, result = pcall(SetPlayerMorale, id, 0)
                if ok and result ~= false then sentMorale[id] = job end
            end
            if sentMorale[id] == job then dispatched[#dispatched+1] = {player_id=id+1,request_id=job} end
        end
    end
    if #observed == 0 and #dispatched == 0 then return end
    local path = responsePath .. '.tmp'
    local output = assert(io.open(path, 'wb'))
    local written = output:write(json.encode({version=1, nonce=req.nonce, team=req.team,
        save_uid=req.save_uid, captured_at=os.time(), players=observed,morale=dispatched}))
    local closed = output:close()
    if written and closed and os.rename(path, responsePath) then
        lastNonce = req.nonce
        LOGGER:LogInfo('CHATFC27_OVERALL: live readback ready (' .. #observed .. ')')
    else
        os.remove(path)
    end
end

function ChatFC27ApplyOverall()
    if busy then return end
    busy = true
    local ok = pcall(apply)
    busy = false
    if not ok then LOGGER:LogError('CHATFC27_OVERALL: request refused') end
end

CHATFC27_MORALE_QUEUE = true
if alreadyInstalled then return end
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
    if id and CONST_CM_EVENTS_NAMES[id] == name then triggers[id] = true end
end
AddEventHandler('post__CareerModeEvent', function(_, id, _, _)
    if triggers[id] then ChatFC27ApplyOverall() end
end)
LOGGER:LogInfo('CHATFC27_OVERALL: career handler registered')
