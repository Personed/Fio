# Fio

Um agente na nuvem para acompanhar vários projetos de software, do pedido do cliente à demonstração da entrega.

**Fase atual · Base inicial em construção.** O repositório contém o planejamento, um monólito Rust inicial, autenticação com sessões revogáveis, vínculo inicial de GitHub App com concessões por repositório, fila durável com caixa de saída transacional, objetivos versionados com retomada, projeção inicial de fatos GitHub, retomada de objetivos por checks, agendadores de trabalho/envio, automação inicial de benchmarks de capacidade e a primeira interface web de Conversa, Projetos e Decisões em um ambiente local reproduzível. Integrações reais de repositório, agente completo e cobrança ainda serão implementados nas próximas issues.

[Começar por F01](https://github.com/Personed/Fio/issues/2) · [Acompanhar o plano](https://github.com/Personed/Fio/issues/1) · [Consultar os sete marcos](https://github.com/Personed/Fio/milestones)

## Desenvolvimento local

Pré-requisitos: Rust estável, Node.js 24, PostgreSQL local com `initdb`/`pg_ctl` e [`just`](https://github.com/casey/just). Docker, Docker Compose, Docker Engine e Kubernetes não são usados nem exigidos. Em máquinas destinadas a executar código de clientes ou o agente ativo, também são necessários KVM, Firecracker e jailer da mesma versão; o orquestrador precisa de root ou capacidades equivalentes para criar jails/cgroups. Sem esses recursos a execução fica bloqueada, nunca delegada ao host.

```bash
cp .env.example .env
just setup
just dev
```

Comandos de verificação já disponíveis:

```bash
just check       # formatação, Clippy, lint e tipos
just test        # testes Rust, PostgreSQL/RLS, autenticação, GitHub App, fila durável, objetivos e build web
just e2e         # PostgreSQL real e readiness do serviço
just bench-small # coleta preliminar do ambiente
just test-kvm    # benchmark inicial Firecracker/Jailer/KVM
just bench-project-runtime # boot, memória, CPU e concorrência do runtime de projeto em KVM
just bench-capacity-smoke # validação curta da automação de capacidade
just bench-capacity       # campanha completa de controle/PostgreSQL em 1 e 2 GiB
```

A API local usa `127.0.0.1:4100`; a interface Vite usa `127.0.0.1:4300` e faz proxy para a API. Nenhuma credencial externa é necessária para a suíte determinística. Para exercitar o fluxo OAuth real, configure `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` e mantenha `FIO_AUTH_TEST_MODE=false`; o modo de teste é exclusivo de desenvolvimento e nunca é evidência de homologação.

## Executor remoto inicial de projeto

A separação controle/executor já existe para `project.test_run`. No plano de controle, configure `FIO_CONTROL_SECRET` e um `FIO_EXECUTOR_CHANNEL_SECRET` distinto, depois execute `fio-orchestrator --control-bridge`. No nó KVM, configure somente `FIO_EXECUTOR_CHANNEL_SECRET`, `FIO_EXECUTOR_CONTROL_URL`, `FIO_EXECUTOR_NODE_ID` e os caminhos Firecracker — nunca `DATABASE_URL` funcional nem `FIO_CONTROL_SECRET` — e execute `fio-orchestrator --remote-project-executor`. Use um workdir exclusivo por processo executor; o modo local de teste usa HTTP em loopback; implantação real exige rede privada/TLS e continua pendente de homologação em hosts físicos distintos. Inferência de modelo e passos de plano ainda usam o caminho direto legado.

## Uma entrega de exemplo

> “Editei um orçamento sem internet e perdi o valor ao reabrir. Outra pessoa também estava mexendo nele.”

O responsável cola a mensagem ou recebe o áudio por WhatsApp. O Fio registra o combinado, pergunta o que fazer em caso de conflito e acompanha os PRs de pessoas ou ferramentas como Devin. Na conversa, um bloco mostra quais critérios têm prova e o que falta.

O agente compara as mudanças com o plano, consulta a revisão do CodeRabbit quando conectado e pode preparar uma correção autorizada em PR de rascunho. A equipe confere as provas, revisa a mensagem e autoriza o envio. O cliente vê uma demonstração privada e pode aceitar ou relatar que o problema persiste. A publicação do projeto continua com o responsável.

## O que permanece simples

- Um agente, uma conversa interna e três áreas, **Conversa**, **Projetos** e **Decisões**. Cada cliente recebe apenas sua própria prévia.
- Modelo escolhido pelo responsável, limites por entrega, memória de decisões e retomada sem chamadas de IA em espera.
- Controle em Rust, web em React e PostgreSQL compartilhado. Execução ativa em microVMs Firecracker/KVM descartáveis, sem Docker ou fallback de execução no host.

## Por onde começar

| Documento | Pergunta que responde |
| --- | --- |
| [PRD](PRD.md) | O que o cliente precisa conseguir fazer e como avaliar o resultado? |
| [SDD](SDD.md) | Como funcionam autorização, estados, integrações, prova e reabertura? |
| [AGENTS.md](AGENTS.md) | Quais regras de execução, teste e revisão devem ser seguidas? |
| [Roadmap](ROADMAP.md) | Quais tarefas estão no caminho de lançamento e quais são suas dependências? |
| [Capacidade](docs/adr/0001-dados-e-capacidade.md) | Como dimensionar o controle e o banco sem presumir escala? |
| [Execução](docs/adr/0002-execucao-firecracker-kvm.md) | Onde o agente e o código dos clientes serão executados? |
| [Inferência durável](docs/adr/0003-inferencia-fila-ledger.md) | Como inferência, fila, reserva e recibo permanecem consistentes após falhas? |
| [Plano e próximo passo](docs/adr/0004-plano-proximo-passo.md) | Como propostas do modelo viram execução revisável sem inferência ociosa? |
| [Decisões humanas](docs/DECISOES.md) | Como escolhas operacionais são versionadas, expiradas e aplicadas uma única vez? |
| [Assinaturas](docs/ASSINATURAS.md) | Como conciliar franquias, minutos, mensagens e custo por entrega aceita? |
| [Vínculos da entrega](docs/VINCULOS_ENTREGA.md) | Como pedido, cliente, fontes, critérios e PRs são versionados e corrigidos? |
| [Projeção da entrega](docs/PROJECAO_ENTREGA.md) | Como o bloco tipado, cursor, prévia privada e fallback da entrega funcionam? |
| [Modelo e inferência](docs/MODELO.md) | Como o modelo é mediado, cobrado, registrado e isolado sem troca silenciosa? |
| [Validação](docs/VALIDACAO.md) | Quais testes e provas faltam para o piloto e a primeira venda? |

A primeira prova em leitura está em [#14](https://github.com/Personed/Fio/issues/14). A continuidade e a revisão estão em [#23](https://github.com/Personed/Fio/issues/23). A correção isolada até o PR está em [#30](https://github.com/Personed/Fio/issues/30). O aceite do cliente está em [#60](https://github.com/Personed/Fio/issues/60) e a homologação completa em [#65](https://github.com/Personed/Fio/issues/65). A decisão de lançamento está em [#45](https://github.com/Personed/Fio/issues/45).
