# Runtime inicial do agente em Firecracker/KVM

Este documento descreve a primeira implementação executável do runtime ativo do agente. Ela usa o contrato de [execução](CONTRATO_EXECUTOR.md), o [ADR 0002](adr/0002-execucao-firecracker-kvm.md) e o comando `just test-kvm`.

## Componentes

- `crates/guest-agent`: binário estático mínimo executado como `/fio-agent` dentro da microVM. Ele remove privilégios para UID/GID 65534 antes de escutar o canal, não acessa banco, rede, Docker, credenciais permanentes ou disco do host.
- `crates/guest-protocol`: quadros JSON delimitados por comprimento, porta vsock e autenticação da proposta.
- `crates/firecracker/src/agent.rs`: prepara a especificação a partir do contrato, cria a microVM exclusiva, troca o contexto mínimo por vsock, valida operação/lease/autenticação da resposta e destrói a microVM antes de retornar.
- `scripts/prepare_agent_rootfs.sh`: cria uma rootfs ext4 mínima de 32 MiB contendo o agente estático, o executor inicial de projeto e `/work`; não depende de imagem Docker nem de uma distribuição completa.
- `scripts/test_kvm_agent.sh`: prova operacional real em KVM.

## Canal e contexto

A microVM recebe `init=/fio-agent`, rede Firecracker desabilitada e dispositivo virtio-vsock. O controle abre o canal host-initiated pela Unix socket exclusiva do jail e envia somente:

- operação e geração de lease;
- identificador opaco do espaço;
- token curto da credencial da operação e vencimento;
- digest de estado lógico anterior, quando existe;
- modelo explicitamente selecionado;
- resumo limitado do objetivo.

O convidado não possui rede. Ele pede inferência pelo vsock ao intermediário do controle, conforme [adaptador de modelo](MODELO.md), e responde uma proposta estruturada. A resposta é autenticada com HMAC usando o token curto da operação como chave de canal. Isso comprova a integridade da resposta nesse canal; não é atestado remoto nem prova de modelo confiável. O controle continua sendo a única autoridade para ferramentas, provedores, custo e efeitos externos.

## Prova automatizada

`just test-kvm` exige `/dev/kvm` real e sudo/root para o jailer. Se KVM não existir ou o caminho não for o dispositivo KVM esperado, o comando falha sem fallback. A prova executa:

1. uma microVM de agente e destruição com recibo;
2. duas microVMs sucessivas do mesmo espaço, com a segunda restaurando digest de estado lógico;
3. duas microVMs concorrentes em espaços distintos;
4. cancelamento imediato após a partida;
5. remoção por inatividade quando nenhum canal é estabelecido;
6. órfão deixado propositalmente e reconciliação com validação de ID/cgroup antes do encerramento;
7. saída de modelo válida mediada pelo controle e rejeição de troca silenciosa de modelo, JSON inválido, saída truncada e indisponibilidade;
8. tentativa com KVM inválido, que precisa falhar sem executar no host.

Os artefatos sanitizados ficam em `docs/evidence/f50/` no PR correspondente. As saídas não incluem objetivo real, segredos ou dados de clientes.

## Limites desta fatia

- A inferência comprovada usa provedor determinístico; o adaptador real existe, mas ainda não passou por homologação externa autorizada.
- A execução ainda não é persistida na fila/banco nem ligada aos objetivos do servidor.
- O orquestrador de prova do agente roda no mesmo nó de desenvolvimento. `project.test_run` já tem separação remota inicial documentada em [EXECUCAO_PROJETO.md](EXECUCAO_PROJETO.md), mas a separação de inferência/plano, a homologação em hosts físicos e o inventário completo de capacidade pertencem às próximas entregas.
- O consumo tem recibo sanitizado do adaptador, mas ainda não é persistido/liquidado no ledger F14 nem medido no formato completo de recibo F23 de microVM; falta custo monetário da execução.
- O convidado do agente não executa código de projeto; a primeira microVM separada de projeto está em [EXECUCAO_PROJETO.md](EXECUCAO_PROJETO.md), ainda sem integração à fila.
- A rootfs mínima atende este runtime inicial. Ferramentas futuras precisarão de perfis versionados por digest, sem reintroduzir Docker.
