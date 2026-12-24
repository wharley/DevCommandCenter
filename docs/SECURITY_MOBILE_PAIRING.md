# Mobile Pairing — Threat Model & Security Architecture

Status: implementado · 2026-10-09
Escopo: pareamento e acesso do app nativo (`apps/mobile`) ao desktop DCC
pelo relay, com Noise de ponta a ponta. Código: `crates/dcc-remote` (Rust),
`packages/remote-protocol` (TypeScript), `src-tauri/src/remote_connector.rs`
(conector do desktop), `src-tauri/src/pairing.rs` (aparelhos e auditoria),
`src-tauri/src/remote_push.rs` (notificações push) e `apps/relay` (o relay).

## 1. Objetivo

Permitir que o celular do mesmo usuário acompanhe e responda sessões do
desktop de qualquer rede, sem abrir porta no computador, sem VPN e sem conta,
e sem que o relay no meio consiga ler ou alterar o conteúdo.

Não objetivos:

- Compartilhamento de acesso entre usuários distintos (cada aparelho pareia
  com um desktop específico).
- Esconder do relay os metadados de tráfego (ver §5).
- Autenticação entre desktops ou de scripts locais — isso é a API HTTP local
  (§4.7).

## 2. Ativos a proteger

| Ativo | Por que importa |
|-------|-----------------|
| Chave estática Noise do celular | Única prova de que um aparelho foi aprovado |
| Chave estática Noise do desktop | Identifica o desktop no QR e em toda reconexão |
| Segredo do QR (`otp`) | Durante 5 minutos, permite pedir um pareamento |
| Banco de sessões/workspaces | Contém prompts, código e saídas dos agentes |
| Capacidade de agir nas sessões | Mensagens, interrupções e respostas a permissões |
| Token de push do celular | Quem o tem pode mandar notificações para o aparelho |

## 3. Modelo de adversário

Considera-se um adversário que **pode**:

- Operar ou comprometer o relay, ou observar a rede entre as pontas.
- Gravar, reordenar, descartar ou injetar frames no relay.
- Conectar-se à sala do desktop como se fosse um celular.
- Fotografar o QR exibido no desktop.
- Roubar a API key ou o bearer de um servidor `dccd-http`.

Não considera:

- Atacante com root no celular ou no desktop.
- Atacante com acesso físico ao desktop desbloqueado.
- Quebra de X25519, ChaCha20-Poly1305 ou SHA-256.

## 4. Defesas

### 4.1 Nada escuta na rede

O desktop abre uma conexão de **saída** (WebSocket) para o relay, padrão
`wss://relay.devcommandcenter.com`, e só enquanto houver celular pareado ou
um QR aberto. O celular entra na mesma sala. A API HTTP do app desktop escuta
só em `127.0.0.1`; as requisições do celular são decifradas pelo conector e
rodam no mesmo roteador dentro do processo, nunca por socket.

O relay pode ser outro: o código está em `apps/relay` e o endereço é
configurável em Configurações → Conexões ou por `DCC_RELAY_URL`. Só `wss://`
é aceito (`ws://` apenas para localhost).

### 4.2 QR de uso único

```
dcc://pair#v=1&relay=<wss url>&room=<sala>&pk=<chave do desktop>&otp=<segredo>
```

- Tudo fica no fragmento (`#`), que nenhum servidor recebe.
- `room` é o id da sala (128 bits aleatórios); `pk` é a chave estática Noise
  do desktop; `otp` são 128 bits aleatórios.
- O `otp` vale **5 minutos** e **uma vez**, e nunca atravessa o relay: o
  celular prova que o conhece pela PSK derivada dele (HKDF-SHA256,
  `dcc-remote/v1`). O handshake identifica a oferta por um `pair_id` também
  derivado, que não revela o segredo.
- As ofertas vivem só na memória do processo do desktop.

### 4.3 Pareamento: `Noise_IKpsk2` + aprovação humana

`Noise_IKpsk2_25519_ChaChaPoly_SHA256`, com prólogo `dcc-remote/v1`. O
celular é sempre o iniciador (conhece a chave do desktop pelo QR):

1. O celular envia a mensagem 1, com sua chave estática e o `pair_id`.
2. O desktop só responde se a oferta existir, não estiver usada nem expirada,
   e mistura a PSK na mensagem 2: só quem tem o mesmo `otp` lê a resposta.
3. O primeiro frame cifrado do celular prova a posse do segredo; só então a
   oferta é consumida.
4. O desktop mostra um pedido de aprovação com o nome do aparelho e o
   **fingerprint** da chave do celular (6 bytes do SHA-256, ex.
   `3F9A-0C12-B7E4`). O celular mostra o mesmo código; a pessoa aprova só se
   os dois baterem. Sem resposta em 2 minutos, o pedido cai.
5. Aprovado, a chave pública Noise do celular é fixada em
   `paired_devices.noise_public_key`.

Quem fotografa o QR ainda precisa ser aprovado no desktop, com um
fingerprint que não é o do celular da pessoa.

### 4.4 Reconexão: `Noise_IK` com chave fixada

`Noise_IK_25519_ChaChaPoly_SHA256`: o desktop lê a chave estática do celular
na mensagem 1 e só responde se ela pertencer a um aparelho aprovado e não
revogado. Qualquer outra chave é recusada (close `4401`) e registrada como
`relay_refused`. Não há senha, token ou sessão para vazar: a credencial é a
chave privada, que fica no Keychain (iOS) / Keystore (Android) do celular. O
build web do app é só para demonstração e testes; nele a chave fica em
`localStorage`.

Depois do handshake, tudo segue cifrado de ponta a ponta (ChaCha20-Poly1305),
com fragmentação para mensagens grandes.

### 4.5 O que um aparelho pareado alcança

O conector só repassa caminhos em `/api/v1/` e recusa `/api/v1/auth/`,
`/api/v1/remote/` e `/api/v1/terminals/`, além de `/rpc` e `/auth/`. As
únicas exceções são `/api/v1/remote/push-token` e `/api/v1/remote/presence`,
que o próprio conector atende sem passar pelo roteador e que só agem sobre o
aparelho daquela conexão (§4.9). Um
celular não pode aprovar outros celulares, gerar QR, rotacionar credenciais
nem abrir terminais. Cabeçalhos de credencial (`Authorization`, `X-API-Key`)
vindos do celular são descartados; a identidade do aparelho entra só como
extensão interna da requisição, que a rede não consegue forjar.

### 4.6 Revogação e limite de aparelhos

- **Revogar** (Configurações → Conexões → Dispositivos pareados) marca
  `revoked_at`, apaga o token de push do aparelho e derruba na
  hora a conexão aberta daquele aparelho (close `4499`). Conexões abertas
  também revalidam o aparelho a cada 15 s, o que cobre uma revogação feita
  por outro processo no mesmo banco. A chave revogada não reconecta; voltar
  exige um novo pareamento, com QR e aprovação.
- No máximo **10** aparelhos ativos por desktop; acima disso o pareamento é
  recusado (close `4429`) até que um seja revogado.
- Aparelhos do pareamento antigo pela rede local (sem chave Noise) são
  revogados automaticamente na atualização (`legacy_device_retired`) e não
  ocupam vagas.

### 4.6.1 Máquinas do mesmo usuário

Um desktop pareado com uma máquina (outro DCC) apresenta a ela os celulares
pareados com ele, para que cheguem à máquina com o desktop desligado. Código:
`phone_introductions.rs` e `http_api/machine_phones.rs`.

- Só vão **chaves públicas**, nome e sistema de cada celular, pelo canal
  Noise já pareado (`PUT /api/v1/machine/phones`). A API key não basta: a
  máquina precisa saber qual desktop apresenta.
- O aparelho apresentado é sempre um celular, com o alcance do §4.5, mesmo
  que a lista diga outra coisa. O desktop que apresenta já tinha acesso maior
  que esse à máquina.
- O celular recebe do desktop o relay, a sala e a chave pública da máquina,
  e entra por `Noise_IK` (§4.4), sem QR novo.
- **No celular**, esses endereços e o nome do desktop ficam no
  Keychain/Keystore com o pareamento.
  Para abrir com o desktop fora, o app guarda também a última lista de cada
  computador (nomes de tarefas e projetos, pastas, estado) e a equipe (só nome
  e aparência de cada agente), na pasta privada do app e sem trechos de conversa nem pedidos em aberto. Os dois são
  apagados ao esquecer o computador ou quando ele revoga o celular.
- **Revogar vale nos dois lados.** O desktop manda sempre a lista inteira, a
  cada contato; quem saiu dela é revogado na máquina. Revogar o desktop na
  máquina revoga os celulares que só ele apresentou. Um celular revogado na
  própria máquina não volta pela lista.
- **Máquina fora do ar:** a revogação chega no próximo contato. Até lá o
  celular ainda a alcança, e Conexões diz que falta avisar. Remover uma
  máquina fora do ar do desktop não retira os celulares dela: revogue-os
  antes, ou revogue o desktop na máquina.

### 4.7 API HTTP local

- O app desktop serve a API só em `127.0.0.1`, protegida por `X-API-Key`.
- A API key é aleatória por instalação (256 bits), gravada em
  `~/.dcc/http-config.json` com permissão `0600`. O servidor se recusa a
  subir com a antiga chave padrão pública.
- O `dccd-http` (servidor sem interface) também escuta em loopback por
  padrão. Só um `DCC_HTTP_HOST` explícito fora de loopback o expõe na rede;
  aí a API key deixa de bastar e é exigido o bearer do operador
  (`DCC_HTTP_BEARER_TOKEN`, com expiração e rotação em
  `POST /api/v1/auth/bearer/rotate`). O celular não usa esse caminho.

### 4.8 Relay

- O desktop prova ao relay que é dono da sala com um segredo próprio
  (`x-dcc-room-secret`); o relay guarda só o SHA-256 dele. O celular não tem
  credencial no relay: quem o autentica é o desktop, via Noise.
- O relay aceita só frames binários de até 65 537 bytes, limita cada celular
  a 100 frames/s (rajada de 300) e a 8 celulares por sala, e não registra
  nada sobre o conteúdo.

### 4.9 Notificações push

O desktop manda as notificações direto para o serviço de push da Expo
(`POST https://exp.host/--/api/v2/push/send`), que repassa à Apple (APNs) ou
ao Google (FCM). Não há servidor do projeto no meio.

- **Token só pelo canal cifrado.** O celular entrega seu Expo push token com
  `PUT /api/v1/remote/push-token` dentro do canal Noise; o relay não o vê. O
  conector aceita só o formato de token da Expo e grava em
  `paired_devices.push_token` com validade de 48 h, renovada a cada conexão.
  `DELETE` no mesmo caminho (desligar no app) apaga; revogar o aparelho
  também. Um token que a Expo diz não existir mais (`DeviceNotRegistered`, no
  ticket do envio ou no recibo lido depois) é apagado
  (`push_token_forgotten`).
- **O que sai do computador para Expo, Apple e Google**, por notificação:
  o token do aparelho; o título `DCC`; o corpo com o **nome do projeto** e o
  tipo do aviso ("precisa de você", "tarefa concluída", "tarefa
  interrompida") — um nome que pareça caminho é trocado por texto genérico;
  e em `data` o **id da sessão** (para o toque abrir a conversa) e o tipo.
  Mais o IP do computador e o horário. **Nunca** a conversa, o comando, o
  arquivo ou o título do pedido de permissão.
- **Presença.** O app informa pelo canal (`PUT /api/v1/remote/presence`) se
  está em primeiro plano, de novo a cada 30 s; o desktop não manda push a esse
  aparelho enquanto a informação tiver menos de 75 s.
- **Limites.** Cada pedido ou turno notifica uma vez; no máximo 5
  notificações por aparelho por minuto.
- **Desktop e máquina (§4.6.1).** O celular entrega o token e a presença a
  cada computador que alcança, pelo canal cifrado de cada um; a máquina também
  passa a falar com a Expo, com os mesmos dados e limites. Um aviso de tarefa
  da máquina sai de um só: o desktop envia e confirma
  (`POST /api/v1/machine/alerts/handled`, só para um desktop pareado, com a
  chave do aviso e as chaves públicas dos celulares atendidos). Sem desktop
  conectado a máquina envia na hora; sem confirmação em 10 s, também. Ao
  voltar, o desktop pergunta quem já foi avisado e não repete. Se só a
  confirmação se perder, o aviso pode chegar duas vezes. Desligar os avisos
  apaga o token em todos; um computador fora do ar apaga quando o celular
  volta a falar com ele ou quando a validade de 48 h acaba. Código:
  `push_handoff.rs` e `http_api/machine_alerts.rs`.

Limitação aceita: a Expo oferece "segurança reforçada" de push (um access
token exigido em cada envio), mas esse segredo teria de viver no desktop, que
é open source e roda na máquina de cada usuário. Sem ele, quem obtiver o token
de um aparelho pode mandar notificações para ele — não ler nada nem agir no
desktop. Por isso o token só circula cifrado e nunca é registrado em log.

## 5. O que o relay vê

| Vê | Não vê |
|----|--------|
| Id da sala | Requisições, respostas e eventos |
| Endereços IP do desktop e do celular | Prompts, código, saídas dos agentes |
| Horários e tamanhos dos frames | O segredo do QR e as chaves privadas |

Um relay malicioso pode derrubar ou atrasar a conexão (negação de serviço),
mas não ler, alterar sem ser detectado nem se passar por uma das pontas.

## 6. Limites conhecidos

1. **Metadados visíveis ao relay** (§5). Quem precisa escondê-los pode
   hospedar o próprio relay (`apps/relay`).
2. **Chave do desktop em disco**: a chave privada estática do desktop e o
   segredo da sala ficam no banco local (tabela `remote_relay`). Quem lê esse
   arquivo pode se passar pelo desktop.
3. **Sem expiração automática**: um aparelho fica pareado até ser revogado.
4. **Aprovação depende da pessoa**: aprovar sem comparar o fingerprint anula
   a proteção contra QR fotografado.
5. **Texto da notificação em claro** para Expo, Apple e Google: nome do
   projeto, tipo do aviso e id da sessão (§4.9). Quem não quer isso deixa as
   notificações desligadas no app.

## 7. Auditoria

Trilha persistente em `pair_audit_log`, visível em Configurações →
Conexões → log de auditoria:

```
event                  | quando dispara
-----------------------|-----------------------------------------------
relay_offer            | um QR de pareamento foi gerado
relay_offer_invalid    | pedido com QR desconhecido, usado ou expirado
relay_pair_denied      | a pessoa recusou o pareamento
pair                   | aparelho aprovado e fixado
relay_refused          | chave não aprovada (ou revogada) tentou reconectar
limit_reached          | pareamento recusado pelo limite de aparelhos
revoke                 | aparelho revogado
legacy_device_retired  | aparelho do pareamento antigo pela rede local revogado
push_token_set         | o aparelho registrou um token de push novo
push_token_cleared     | o aparelho desligou as notificações
push_token_forgotten   | a Expo disse que o app saiu do aparelho (DeviceNotRegistered)
```

A trilha é local — não é enviada para nenhum serviço externo.

## 8. Resumo rápido

```
┌────────────────────────────────────────────────────────────────┐
│ 1. Transporte                                                  │
│    conexão de saída ao relay · API local só em 127.0.0.1       │
├────────────────────────────────────────────────────────────────┤
│ 2. Pareamento                                                  │
│    QR com otp de 128 bits · 5 min · uso único ·                │
│    Noise_IKpsk2 · aprovação no desktop com fingerprint         │
├────────────────────────────────────────────────────────────────┤
│ 3. Reconexão                                                   │
│    Noise_IK · só chaves fixadas e não revogadas                │
├────────────────────────────────────────────────────────────────┤
│ 4. Cifragem                                                    │
│    ChaCha20-Poly1305 de ponta a ponta · relay só vê bytes      │
├────────────────────────────────────────────────────────────────┤
│ 5. Revogação                                                   │
│    imediata · derruba a conexão aberta · até 10 aparelhos      │
├────────────────────────────────────────────────────────────────┤
│ 6. Notificações                                                │
│    token só pelo canal cifrado · texto genérico via Expo ·     │
│    nada para app aberto · revogar apaga o token                │
├────────────────────────────────────────────────────────────────┤
│ 7. Auditoria                                                   │
│    pair_audit_log local                                        │
└────────────────────────────────────────────────────────────────┘
```
