-- On-demand capture. Execute only from the career menu.
-- With no capture request, the configured hotkey can apply pending player changes.
local root = assert(os.getenv('LOCALAPPDATA')) .. '/ChatFC27/live/'
local json = require 'imports/external/json'

local f = io.open(root .. 'request.json', 'rb')
if not f then
    if type(ChatFC27ApplyOverall) == 'function' then ChatFC27ApplyOverall() end
    return
end
local input = f:read(8193); f:close()
assert(#input <= 8192, 'request too large')
local req = json.decode(input)
local function hex(s, n) return type(s) == 'string' and #s == n and s:match('^[0-9a-f]+$') ~= nil end
assert(req.version == 1 and hex(req.request_id, 32) and hex(req.nonce, 32)
    and hex(req.career, 64) and hex(req.base_revision, 64), 'invalid request')
local response = {version=1, request_id=req.request_id, nonce=req.nonce,
    career=req.career, base_revision=req.base_revision, captured_at=os.time()}
local function integer(v, lo, hi) return type(v)=='number' and v==math.floor(v) and v>=lo and v<=hi end
local ok, err = pcall(function()
    assert((LE_VERSION == 'v27.1.6' or LE_VERSION == 'v27.1.9' or LE_VERSION == 'v27.2.1')
        and LE_GAME_MODULE_NAME == 'FC27.exe', 'unsupported_version')
    assert(type(req.requested_at)=='number' and math.abs(os.time()-req.requested_at)<=60, 'expired_request')
    assert(IsInCM() == true, 'career_unavailable')
    require 'imports/career_mode/helpers'
    require 'imports/other/helpers'
    local team, day = GetUserTeamID(), GetCurrentDate()
    assert(integer(team,1,200000) and team==req.expected_team, 'team_mismatch')
    local name = GetTeamName(team)
    assert(type(name)=='string' and #name>0 and #name<=160, 'team_unavailable')
    assert(type(day)=='table' and integer(day.year,2000,2120) and integer(day.month,1,12) and integer(day.day,1,31), 'date_unavailable')
    local db = assert(LE and LE.db, 'database_unavailable')
    local function table_checked(name, limit, fields)
        local t = assert(db:GetTable(name), 'table_unavailable')
        assert(t.name == name and integer(t.written_records,0,limit) and type(t.fields)=='table', 'table_invalid')
        for _, field in ipairs(fields) do assert(t.fields[field], 'field_unavailable') end
        return t
    end
    local function each(t, fn)
        local seen, count = {}, 0
        local rec = t.written_records > 0 and t:GetFirstRecord() or 0
        while type(rec)=='number' and rec>0 do
            assert(not seen[rec] and count<t.written_records, 'iterator_invalid')
            seen[rec]=true; count=count+1; fn(t,rec); rec=t:GetNextValidRecord()
        end
        assert(rec==0, 'iterator_invalid')
    end
    -- Read the existing Live Editor identity; GetSaveUID may create one.
    assert(type(req.expected_save_uid)=='string' and #req.expected_save_uid==31
        and req.expected_save_uid:match('^[0-9a-f]+$'), 'uid_required')
    local agents=table_checked('agents',10000,{'agentid','firstname','surname','commonname'})
    local afd=agents.fields.agentid.fld_desc
    assert(agents.fields.agentid.shortname=='GsxF' and type(afd)=='table' and afd.depth==19 and afd.min==1, 'uid_schema_invalid')
    for key, short in pairs({firstname='HdeP',surname='rREd',commonname='xnfZ'}) do
        local field=agents.fields[key]
        assert(field.shortname==short and field.type==0 and field.fld_desc.depth==640, 'uid_schema_invalid')
    end
    local function read_uid()
        agents=table_checked('agents',10000,{'agentid','firstname','surname','commonname'})
        local uid, matches=nil, 0
        each(agents,function(t,r)
            if t:GetRecordFieldValue(r,'agentid')==499999 then
                assert(t:GetRecordFieldValue(r,'firstname')=='Live' and t:GetRecordFieldValue(r,'surname')=='Editor', 'uid_schema_invalid')
                uid=t:GetRecordFieldValue(r,'commonname'); matches=matches+1
            end
        end)
        assert(matches==1, 'uid_mismatch')
        return uid
    end
    local uid=read_uid()
    assert(uid==req.expected_save_uid, 'uid_mismatch')
    local ratings = {}
    local history = table_checked('career_playermatchratinghistory',2000,{'playerid','date','rating','minsplayed'})
    for key, exp in pairs({playerid={19,0},date={19,20080101},rating={7,-1},minsplayed={8,-1}}) do
        local d=history.fields[key].fld_desc
        assert(type(d)=='table' and d.depth==exp[1] and d.min==exp[2], 'field_invalid')
    end
    each(history,function(t,r)
        local id,date,rating,minutes=t:GetRecordFieldValue(r,'playerid'),t:GetRecordFieldValue(r,'date'),t:GetRecordFieldValue(r,'rating'),t:GetRecordFieldValue(r,'minsplayed')
        assert(integer(id,0,500000) and integer(date,20080101,20601231) and integer(rating,-1,100) and integer(minutes,-1,140), 'rating_invalid')
        ratings[#ratings+1]={player_id=id,date=date,rating=rating,minutes=minutes}
    end)
    local links=table_checked('teamplayerlinks',65535,{'teamid','playerid','jerseynumber'})
    local function numeric_fields(t, specs)
        for key,spec in pairs(specs) do
            local f=t.fields[key]; local d=f and f.fld_desc
            assert(f and f.type==3 and f.shortname==spec[1] and type(d)=='table'
                and d.depth==spec[2] and d.min==spec[3], 'field_invalid')
        end
    end
    numeric_fields(links,{teamid={'mCXg',18,-1},playerid={'ykFq',19,-1},jerseynumber={'JFiY',7,1}})
    local ids, jerseys, count={}, {}, 0
    each(links,function(t,r)
        local tid=t:GetRecordFieldValue(r,'teamid')
        local id=t:GetRecordFieldValue(r,'playerid')
        if tid==team then
            local number=t:GetRecordFieldValue(r,'jerseynumber')
            assert(integer(id,1,500000) and integer(number,1,99) and not jerseys[id], 'jersey_invalid')
            jerseys[id]=number; ids[id]=true; count=count+1
        end
    end)
    assert(count>0 and count<=200, 'squad_unavailable')
    local player_table=table_checked('players',65535,{'playerid','overallrating'})
    numeric_fields(player_table,{playerid={'ykFq',19,-1},overallrating={'UERs',7,1}})
    local overall={}
    each(player_table,function(t,r)
        local id=t:GetRecordFieldValue(r,'playerid')
        if ids[id] then
            local rating=t:GetRecordFieldValue(r,'overallrating')
            assert(integer(rating,1,99) and not overall[id], 'overall_invalid')
            overall[id]=rating
        end
    end)
    local players={}
    for id in pairs(ids) do
        local player_name=GetPlayerName(id)
        assert(type(player_name)=='string' and #player_name>0 and #player_name<=160, 'player_name_unavailable')
        assert(jerseys[id] and overall[id], 'player_data_unavailable')
        players[#players+1]={player_id=id,name=player_name,jersey=jerseys[id],rating=overall[id]}
    end
    table.sort(players,function(a,b) return a.player_id<b.player_id end)
    local after=GetCurrentDate()
    assert(IsInCM()==true and GetUserTeamID()==team and GetTeamName(team)==name and after.year==day.year and after.month==day.month and after.day==day.day and read_uid()==uid, 'career_changed')
    response.status='ok'; response.team=team; response.team_name=name; response.save_uid=uid
    response.date=day.year*10000+day.month*100+day.day; response.players=players; response.ratings=ratings
end)
if not ok then
    response.status='error'
    local message=tostring(err)
    response.detail=(message:find('uid_mismatch',1,true) or message:find('team_mismatch',1,true)) and 'career_mismatch' or 'read_failed'
    LOGGER:LogError('CHATFC27_CAPTURE: '..message)
end
local encoded=json.encode(response)
assert(#encoded<=1048576, 'response too large')
local path=root..'response_'..req.nonce..'.json'
local existing=io.open(path,'rb'); assert(not existing, 'response already exists')
local tmp=assert(io.open(path..'.tmp','wb')); assert(tmp:write(encoded)); assert(tmp:close()); assert(os.rename(path..'.tmp',path))
