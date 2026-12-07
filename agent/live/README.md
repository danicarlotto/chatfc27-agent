# Captura da carreira aberta

## Alterações de OVR na carreira aberta

O gravador [apply-overall.lua](apply-overall.lua) é instalado e atualizado pelo agente, somente com a opção "Instalar o script do ChatFC27 na pasta autorun do Live Editor" marcada (desmarcá-la remove o arquivo), como `lua/autorun/chatfc27-apply-overall.lua` na raiz de dados do Live Editor (`HKLM\SOFTWARE\Live Editor\FC 27` -> `Data Dir`, com fallback para `C:\FC 27 Live Editor`). Ele suporta versões `v27.x` com validação estrita de schema das tabelas (`checkedTable`), vincula-se à mesma carreira (`save_uid` e `team`) e dispara **automaticamente** via `post__CareerModeEvent` nos eventos seguros em que `enums.lua` e `consts.lua` concordam (`USER_MATCH_COMPLETED`, `HOURS_PASSED`, `DAY_PASSED`, `ENTERED_HUB_FIRST_TIME`, `PREPARE_FOR_SAVE`, `POST_LOAD_PREPARE` e `PREPARE_FOR_FIRST_SAVE`). Não é necessário copiar arquivos nem executar `ChatFC27ApplyOverall()` manualmente no Lua Engine.

O agente publica a confirmação ao site somente depois de receber o OVR relido. O valor exibido distingue a confirmação na sessão da confirmação no arquivo. O próximo save normal persiste a alteração. Caso o jogo feche com a mudança ainda pendente, o agente continua podendo atualizar o arquivo com backup. A captura geral acionada pelo botão **Sincronizar jogo** mantém o protocolo abaixo.

Conflitos hostis também enfileiram uma redução de moral. A carreira aberta recebe a chamada individual `SetPlayerMorale(id, 0)` no mesmo fluxo. O valor zero é o mínimo documentado e evita aumentar uma moral já baixa. Como a versão instalada não expõe uma leitura numérica da moral, o chat informa que o comando foi enviado. A reação pode ser conferida na Central do Elenco.

## Estado real

A leitura pelo clique ainda não está operacional no jogo. Há implementação local e testes isolados; o gatilho externo ainda não foi validado nem habilitado. Em 16/11, o usuário selecionou o Middlesbrough. A captura manual conferiu o mesmo clube e UID da carreira aberta com o save mais recente; a configuração local foi atualizada para esse arquivo, com backup da configuração anterior. O webapp recebeu uma sincronização do save da nova carreira.

O diagnóstico de 11/11 usou o Launcher v27.1.6, incompatível com o FC27 v1.2.0. Em 16/11, foi encontrada a instalação `D:/EAFC27/FC 27 LE v27.1.9`; o log da sessão iniciada nessa data registra FC27 `1.0.142.12546` e Live Editor `v27.1.9`, par listado como compatível no [manifesto oficial](https://github.com/xAranaktu/FC-27-Live-Editor/blob/main/version.json). `C:/FC 27 Live Editor` continua sendo a raiz de dados compartilhada; sua DLL não identifica o Launcher usado. Os módulos de banco, campos, memória, data e JSON das versões v27.1.6 e v27.1.9 são idênticos; há diferenças em outros arquivos. A captura manual foi conferida na v27.1.9 e essa versão foi acrescentada à lista restrita do script, mantendo as demais validações.

## Implementado

- `agent/Sync.ps1`: consulta a fila autenticada, mantém a atualização periódica do save, chama a captura nos pedidos do site e confere ID/origem da confirmação. `-SaveOnly` é uma escolha explícita do CLI.
- `agent/LiveSync.ps1`: transporte por arquivos atômicos, nonce/revisão/horário/identidade, mutex, mescla de dados sem alterar o cache do save. Envio da tecla exige registro de instalação verificada e hash do script; confere foco do FC27 e restaura a janela anterior quando apropriado. Esse caminho ainda não foi exercitado no jogo.
- `capture.lua`: sonda pontual para `agents`, `teamplayerlinks`, `players` e `career_playermatchratinghistory`, com validação dos descritores, limites e identidade antes/depois. Pedidos de captura geral usam apenas leitura. Sem pedido de captura, o atalho pode delegar para o gravador de OVR já carregado.
- `agent/src/fc27/live_context.rs`: lê o marcador **já existente** no save. Tabela `eqXx`, campo `GsxF` raw ID 499998 (real 499999), firstname `Live`, surname `Editor`, commonname hexadecimal de 31 caracteres. Recusa marcador ausente/duplicado e perfil diferente. A documentação antiga fala em `sponsors`; nos saves examinados o marcador está em `agents`. `GetSaveUID` pode criar marcador e não é usado.
- Web/API: `sync_live` separado do save, preservado quando a revisão do save não muda. Valida pedido ativo, carreira, revisão, horário e campos declarados antes de gravar. Notas históricas podem usar cadastro confiável da mesma base sem reinserir jogador que saiu no elenco atual.

## Contrato

O agente grava `%LOCALAPPDATA%/ChatFC27/live/request.json`: `version=1`, `request_id`/`nonce` (32 hex), `career`/`base_revision` (64 hex), `requested_at` (Unix segundos), `expected_team` (LE nativo) e `expected_save_uid` (31 hex obrigatório). A sonda grava `response_<nonce>.json` com os identificadores, `captured_at`, `status=ok|error`, clube/data/UID e arrays de elenco/notas quando há sucesso. O transporte remove apenas seus artefatos. Nenhum comando vem do webapp.

POST `sync` ao vivo: snapshot schema1 completo, `sync_source=live`, `sync_request`, `sync_base_revision`, `sync_captured_at`, `sync_fields`. Campos herdados do save não são declarados como observados. Falha: POST `agent_result` com carreira/pedido e motivo fechado. Ambos exigem Bearer do agente, que não entra no jogo. O cliente confere `source`, `request_confirmed` e revisão; HTTP 200 sozinho não conclui o pedido.

`hotkey.json` local exige `version=1`, `verified=true`, `key` (112–135), `script_sha256` igual ao arquivo da sonda. **Não foi criado**: o cadastro do atalho no Live Editor, o funcionamento do disparo e o executor/contexto seguro precisam ser demonstrados. `IsInCM` não distingue menu, partida ou carregamento. Não instalar captura recorrente em callback de eventos nem tratar `IsInCM` como detector de menu.

## Pendências de aceite

1. Configurar e provar o gatilho externo, medir duração e estabelecer condições seguras de execução no menu. REA abriu o DLL v27.1.6, mas Ghidra expirou na busca de strings; não produziu evidência de função de hotkeys. A sessão foi fechada.
2. Alterar dado sem salvar, clicar no webapp e confirmar valor novo, nonce/horário recente, UID correto e hash do save inalterado. Conferir também outra carreira, jogo fechado, pedido expirado e contexto inadequado.
3. Identificar fontes de alvos e propostas em memória. Continuam indisponíveis ao vivo.
4. As notas não têm ID de partida. Só enriquecem uma partida já verificada no save quando há uma única partida na data; não importam resultado de nova partida não salva nem provam associação ao relatório. Permanecem provisórias.
5. Conferir o comportamento de IDs também quando o elenco mudar, inclusive em outra carreira. No Middlesbrough, clube nativo +2 e jogador nativo +1 coincidiram com os dados do save.

## Evidências obtidas

Na investigação anterior, 18 testes Rust passaram e o codec release compilou. Na continuação de 16/11, nove testes Lua simulados passaram em `tests/live_capture.py`, junto de `tests/agent_live.ps1`, `tests/agent_sync.py` e `tests/api_events.py`. Eles cobrem validação do perfil, transporte, confirmação e preservação dos dados, mas não substituem o teste no jogo.

No webapp local, um clique real em **Sincronizar jogo**, processado pelo agente em execução única, retornou `error/live_unavailable`, manteve `source=save` e os 25 jogadores do Bournemouth. A interface mostrou falha e preservou os dados. Isso verifica o fluxo de erro, não captura no FC27. A abertura do lançador VBS foi rejeitada pela política automática; o agente da bandeja não foi iniciado por esse teste.

## Diagnóstico anterior preservado

`probe-ratings.lua` foi executado manualmente no Lua Engine v27.1.6, com Hull City no menu. `work/eventos-live/live-ratings-probe.json` contém 57 linhas de histórico sem novo save. Os valores da data observada coincidiram com o save; não comprovam disparo automático ou associação exata à partida. O observador não identificou inclusão não salva de alvo.

## Divergência nos nomes de eventos — 16/11/2026

As tabelas distribuídas pelo Live Editor não concordam sobre alguns IDs. Na v27.1.6, por exemplo, `enums.lua` associa o ID 68 a `SCREEN_HAS_DONE_LOADING`, enquanto `consts.lua` associa esse mesmo ID a `USER_TEAM_PLAYER_FORM_CHANGE`; há divergências também para `USER_SHORTLISTED` e `USER_TRANSFER_OFFER_RECEIVED`. Na v27.1.9 encontrada neste computador, `consts.lua` usa uma lista indexada a partir de 1 e seu resultado também diverge de `enums.lua` em exemplos conferidos com Lua. A raiz de dados ativa contém outra cópia de ambas as listas.

O observador anterior usava `GetCMEventNameByID`, que consulta `consts.lua`. Portanto, os nomes registrados para os IDs 68 e 120 não demonstram o significado real desses eventos. Os IDs brutos continuam válidos como observação, mas só devem ganhar significado de produto após testes controlados na versão em uso.

Foi preparada em `work/eventos-live/profile-v2719` uma cópia de diagnóstico para v27.1.9 e um pedido isolado para o save do Middlesbrough. A primeira leitura confirmou clube e UID, mas recusou os descritores de três campos. Uma segunda sonda leu os metadados reais: `teamplayerlinks.teamid`, `teamplayerlinks.playerid` e `players.playerid` têm mínimo -1. O script e os testes simulados foram corrigidos para esse perfil, preservando as verificações de nome, tipo e largura.

A repetição em `profile-v2719-retry-1` retornou sucesso com 26 jogadores e 144 registros de notas. Os 26 IDs, números de camisa e avaliações gerais coincidiram com o save; o hash do arquivo permaneceu igual. Foi uma leitura manual no menu: ainda não prova captura de uma alteração não salva nem disparo pelo botão. A configuração antiga foi preservada em backup antes de selecionar a carreira confirmada.

O usuário cadastrou F8 para `agent/live/capture.lua`. Um pedido intencionalmente vencido produziu resposta com o mesmo ID/nonce e o log registrou a execução desse arquivo e a recusa por expiração: isso confirma o atalho manual sem ler dados do jogo. O comando de teclado enviado pelo controle externo não produziu resposta; o FC27 foi identificado com nível de integridade superior ao do controle. Foi preparado, mas não executado, um teste curto de F8 como administrador, sem token ou rede, sujeito à autorização do usuário e à confirmação do Windows. Esse teste isolado não habilita a sincronização do webapp.
