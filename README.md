# Fio

Um agente na nuvem para acompanhar vários projetos. Você define a entrega e os limites. O Fio identifica o que está bloqueado, retoma o trabalho quando algo muda e mostra como verificou o resultado.

**Fase atual · Planejamento.** Este repositório contém as especificações e o roteiro de construção. O serviço, as integrações e a cobrança ainda serão implementados.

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
| [Assinaturas](docs/ASSINATURAS.md) | Como limitar despesas, conciliar pagamentos e calcular a margem? |
| [Validação](docs/VALIDACAO.md) | Quais provas faltam para liberar o piloto e a primeira versão paga? |

## Primeiro resultado verificável

A [primeira implementação](https://github.com/Personed/Fio/issues/2) prepara Rust, web, PostgreSQL e integração contínua. O [primeiro fluxo utilizável](https://github.com/Personed/Fio/issues/14) deve sobreviver ao fechamento do navegador e à repetição de um evento. A [entrega em rascunho](https://github.com/Personed/Fio/issues/30) testa o caminho até o código. A [validação da assinatura](https://github.com/Personed/Fio/issues/36) mede custo e margem antes do [lançamento](https://github.com/Personed/Fio/issues/45).

Os números de capacidade e as franquias são parâmetros de experimento. O estado atualizado de cada tarefa e suas evidências ficam nas [issues](https://github.com/Personed/Fio/issues).
