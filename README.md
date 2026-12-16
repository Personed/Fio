# Fio

Um agente na nuvem para acompanhar vários projetos. Você define a entrega e os limites. O Fio identifica o que está bloqueado, retoma o trabalho quando algo muda e mostra como verificou o resultado.

**Fase atual · Base inicial em construção.** O repositório contém as especificações, um monólito Rust inicial, a base da interface web e um ambiente local reproduzível. Integrações reais, agente e cobrança ainda serão implementados nas próximas issues.

## Desenvolvimento local

Pré-requisitos: Rust estável, Node.js 24, PostgreSQL local com `initdb`/`pg_ctl` e [`just`](https://github.com/casey/just). Docker, Docker Compose, Docker Engine e Kubernetes não são usados nem exigidos. Em máquinas destinadas a executar código de clientes, também são necessários KVM, Firecracker e jailer da mesma versão; o orquestrador precisa de root ou capacidades equivalentes para criar jails/cgroups. Sem esses recursos a execução fica bloqueada, nunca delegada ao host.

```bash
cp .env.example .env
just setup
just dev
```

Comandos de verificação:

```bash
just check       # formatação, Clippy, lint e tipos
just test        # testes Rust e build web
just e2e         # sobe PostgreSQL e comprova readiness real
just bench-small # coleta preliminar; o ensaio completo é F06
```

A API local usa `127.0.0.1:4100`; a interface Vite usa `127.0.0.1:4300` e faz proxy para a API. Nenhuma credencial externa é necessária para o cenário inicial.

[Começar pela primeira tarefa](https://github.com/Personed/Fio/issues/2) · [Acompanhar o plano](https://github.com/Personed/Fio/issues/1) · [Ver os sete marcos](https://github.com/Personed/Fio/milestones)

## Como deve funcionar

> Acompanhe o beta. Se a correção da dependência chegar, teste a instalação e a reabertura de uma conversa. Abra um rascunho de PR quando os dois testes passarem. Me chame se precisar mudar o escopo.

A pessoa fecha o navegador. O agente guarda a condição de retomada. Quando o sinal chega, confere a revisão, verifica o orçamento, testa e apresenta evidências. Uma decisão anterior, como manter uma versão estável durante o beta, continua valendo.

A interface reúne **Conversa**, **Projetos** e **Decisões**. O primeiro fluxo acompanha um check do GitHub em leitura. A versão paga acrescenta execução isolada, provas, limites por objetivo e assinatura com consumo visível.

## Por onde começar

| Documento | Pergunta que responde |
| --- | --- |
| [PRD](PRD.md) | Para quem é o Fio e quando uma entrega conta como concluída? |
| [SDD](SDD.md) | Como funcionam o agente, as filas, o isolamento e a verificação? |
| [AGENTS.md](AGENTS.md) | Como desenvolver, testar e apresentar uma mudança? |
| [Roadmap](ROADMAP.md) | Qual trabalho está pronto para começar e de que depende? |
| [Decisão sobre o banco](docs/adr/0001-dados-e-capacidade.md) | Como comparar memória, concorrência e custo antes de dimensionar o servidor? |
| [Decisão sobre execução](docs/adr/0002-execucao-firecracker-kvm.md) | Por que o agente e o código de projetos rodam apenas em microVMs Firecracker/KVM? |
| [Assinaturas](docs/ASSINATURAS.md) | Como limitar despesas, conciliar pagamentos e calcular a margem? |
| [Validação](docs/VALIDACAO.md) | Quais provas faltam para liberar o piloto e a primeira versão paga? |

## Primeiro resultado verificável

A [primeira implementação](https://github.com/Personed/Fio/issues/2) prepara Rust, web, PostgreSQL e integração contínua. O [primeiro fluxo utilizável](https://github.com/Personed/Fio/issues/14) deve sobreviver ao fechamento do navegador e à repetição de um evento. A [entrega em rascunho](https://github.com/Personed/Fio/issues/30) testa o caminho até o código. A [validação da assinatura](https://github.com/Personed/Fio/issues/36) mede custo e margem antes do [lançamento](https://github.com/Personed/Fio/issues/45).

Os números de capacidade e as franquias são parâmetros de experimento. O estado atualizado de cada tarefa e suas evidências ficam nas [issues](https://github.com/Personed/Fio/issues).
