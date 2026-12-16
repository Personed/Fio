# Fio

Um agente na nuvem para acompanhar vários projetos de software, do pedido do cliente à demonstração da entrega.

**Fase atual · Planejamento.** Este repositório documenta a construção do produto. O serviço, as integrações, a execução e a cobrança ainda precisam de implementação e validação.

[Começar por F01](https://github.com/Personed/Fio/issues/2) · [Acompanhar o plano](https://github.com/Personed/Fio/issues/1) · [Consultar os sete marcos](https://github.com/Personed/Fio/milestones)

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
| [Assinaturas](docs/ASSINATURAS.md) | Como conciliar franquias, minutos, mensagens e custo por entrega aceita? |
| [Validação](docs/VALIDACAO.md) | Quais testes e provas faltam para o piloto e a primeira venda? |

A primeira prova em leitura está em [#14](https://github.com/Personed/Fio/issues/14). A continuidade e a revisão estão em [#23](https://github.com/Personed/Fio/issues/23). A correção isolada até o PR está em [#30](https://github.com/Personed/Fio/issues/30). O aceite do cliente está em [#60](https://github.com/Personed/Fio/issues/60) e a homologação completa em [#65](https://github.com/Personed/Fio/issues/65). A decisão de lançamento está em [#45](https://github.com/Personed/Fio/issues/45).
