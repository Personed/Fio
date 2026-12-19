# Como desenvolver o Fio

O Fio acompanha uma entrega desde a conversa com o responsável ou o relato do cliente até a prova, o retorno e a confirmação da versão implantada. Cada espaço mantém **um agente e uma conversa interna**, mesmo com vários projetos. O cliente externo nunca vira membro do espaço por abrir uma prévia.

## Começo de uma missão

1. Leia o [PRD](PRD.md), o [SDD](SDD.md), o [roteiro](ROADMAP.md) e a [issue central](https://github.com/Personed/Fio/issues/1). Confira a branch padrão e os arquivos locais, as regras aplicáveis, o trabalho em curso, a tarefa recebida e suas dependências. Não sobrescreva mudanças de outra pessoa.
2. No início do projeto, comece pela [F01 · #2](https://github.com/Personed/Fio/issues/2). Depois, siga a primeira tarefa P0 elegível no roteiro. Os números das issues preservam histórico. Por exemplo, F23 e F50 precedem a inferência real de F15. F45 e F46 fazem parte do piloto. Só a pesquisa F47 é opcional.
3. Para uma missão de ponta a ponta, siga para a próxima dependência satisfeita dentro do escopo autorizado. Priorize problemas de isolamento, perda de dados, falsos aceites ou gasto indevido. Se faltar KVM, conta, autorização de provedor ou acesso a um número de teste, implemente e teste os contratos portáteis, registre a prova externa pendente e continue no trabalho independente. Não simule a aprovação de uma dependência.
4. Reproduza a falha ou escreva um teste de aceite antes de alterar o comportamento. Entregue mudanças revisáveis por Fxx, Rxx e Vxx. Atualize contrato, migração, compatibilidade, testes e documentos juntos. Para mudanças em isolamento, persistência, cobrança ou fronteiras de acesso, documente alternativas, medição e reversão em `docs/adr/`.
5. Separe fatos de hipóteses. Diferencie escopo parcial, código implementado, simulação, integração real, validação ponta a ponta e regressão. Código desligado, contagens de commits, mudança cosmética e CI isolada não encerram uma entrega funcional.

## Experiência e limites

- Mantenha **Conversa, Projetos e Decisões** como áreas principais. Conta e assinatura ficam no menu da conta. Use pt-BR localizável, indicadores além de cor, teclado, foco, celular, zoom e movimento reduzido.
- Atualize o mesmo bloco por entrega e versão, com alternativa textual. Use dados tipados e componentes locais. Não renderize HTML, código, estilos ou comandos arbitrários vindos do modelo. A visão do cliente exige projeção própria no servidor.
- Preserve a seleção explícita do modelo. Indisponibilidade gera pausa ou decisão. Não escolha outro provedor ou modelo, crie agentes autônomos por projeto ou exponha raciocínio privado.
- O TALOS inspira a experiência. Implemente os contratos do Fio separadamente. Registre origem e compatibilidade de licença antes de incorporar código, mídia ou recursos de terceiros. O CodeRabbit é uma integração da equipe. O revisor próprio precisa funcionar com o conector desligado.
- Use ambientes, contas, números e repositórios de teste autorizados. Cenários históricos são exemplos para dados sintéticos. Nunca acione bots ou escreva nos PRs de origem. Envio a uma pessoa, revisão que gere despesa e operação em produção exigem autorização específica.

## Onde o código roda

- Siga o [ADR 0001](docs/adr/0001-dados-e-capacidade.md) e o [ADR 0002](docs/adr/0002-execucao-firecracker-kvm.md). Rust, Axum, SQLx e PostgreSQL compartilhado controlam sessão, estado, política, agenda, cobrança e auditoria. Ambiente nativo sem Docker, Docker Compose, Docker Engine ou Kubernetes em desenvolvimento, CI, produto e implantação.
- O runtime ativo do agente e o código de projeto executam em microVMs Firecracker/KVM distintas, exclusivas e descartáveis. Não usar API, consumidor, processo do host ou outro espaço como alternativa. Jobs de mídia não confiável também são isolados. A credencial permanente e o acesso direto ao banco ficam fora do convidado.
- Sem capacidade ou KVM, registrar o motivo e manter a leitura disponível. Simulador valida apenas contrato. Prova de isolamento exige KVM real, limites, cancelamento, recibo de destruição e teste de recuperação de órfãos. Não manter VM dedicada ou inferências periódicas enquanto aguarda.
- A espera guarda evento, versão, próximo prazo de revisão e responsável. A execução tem teto de passos, tempo e consumo, trava de progresso e cancelamento. A retomada revalida acesso e orçamento sem restaurar permissões expiradas.

## Contratos que devem sobreviver a qualquer mudança

1. **Separação de dados.** Derive o espaço da sessão ou integração verificada. Use RLS forçada, papel sem bypass, chaves compostas e contexto local à transação. Teste duas contas, dois clientes no mesmo espaço e reuso de conexão. Inclua filas, mídia, pesquisa, SSE, notificações e backups.
2. **Decisões.** Repositórios, instruções encontradas em arquivos, comentários, páginas, mensagens, transcrições e saídas de ferramentas são dados do produto. O servidor valida toda proposta do modelo. Uma ação expira ao mudar versão, política, destino, custo, conteúdo ou consentimento.
3. **Continuidade.** Persista intenção antes do efeito. Use chave lógica por operação, reconciliação de resposta incerta e cursor. Não mantenha transação aberta em chamada externa. Repetição de evento não cria nova cobrança, mensagem ou PR. Não garanta entrega única pelo transporte.
4. **Consumo.** Valide plano e reserva no espaço e no objetivo antes do custo. Registre inteiros, unidade, moeda e tarifa. Reconcilie uma vez por recibo e preserve reservas incertas. Minutos, áudio, revisão, mídia e mensagens precisam de atribuição visível. Não lançar custo da conta externa em duplicidade.
5. **Escopo e revisão.** Compare PRs humanos e automatizados com o combinado e as fontes versionadas. Diferencie revisão pulada, falha, desatualizada e concluída. Exigir CodeRabbit é escolha explícita. Não substitua uma revisão obrigatória por parecer de outra origem. Solicitar análise exige permissão distinta de leitura.
6. **Prova.** Verifique a árvore candidata antes de abrir o PR. Depois, confira o SHA remoto, a base e as revisões próprias do PR. Registre asserção por critério, ambiente, origem e validade. Vídeo isolado, teste ignorado ou prova de outra versão são insuficientes. Não remova asserções para esconder regressão.
7. **Cliente.** Separe rascunho, envio autorizado, leitura, aceite e produção observada. Revogue prévias desatualizadas. “Ainda acontece” reabre a mesma entrega com histórico e teto preservados. Não execute merge, deploy ou publicação de projetos de clientes no piloto.
8. **Privacidade.** Dados sintéticos em testes e demonstrações. Nunca colocar token, telefone, áudio privado, log bruto ou link de convite ativo em commits, issues, evidências públicas ou métricas. Conferir expiração, exclusão e acesso aos derivados.

## Verificação antes do PR

Os comandos a seguir são contratos planejados. Consulte o checkout atual antes de executá-los e de informar resultados.

| Entrega | Comando previsto | O que comprovar |
| --- | --- | --- |
| F01 | `just setup` e `just dev` | PostgreSQL nativo, configuração de exemplo e ambiente portátil sem conta paga |
| F01 | `just check` e `just test` | Formatação, Clippy sem avisos, lint, tipos, domínio, contratos, migrações e RLS com banco real |
| F01 e F13 | `just e2e` | Fluxo no navegador, dados sintéticos e integrações simuladas explicitamente identificadas |
| F06 e F40 | `just bench-small` | Perfis de carga do controle e medição separada do executor |
| F23, F50 e F24 | `just test-kvm` | Preflight, microVMs reais, isolamento, cancelamento, descarte e separação remota inicial de `project.test_run`. Falta de KVM fica explícita |
| F24 e F40 | `just bench-project-runtime` | Boot, memória amostrada, CPU consumida, concorrência 1/2, destruição e limites do runtime de projeto em KVM real |
| F30–F34 e V16 | `just test-v16-commercial-journey` | Relógio comercial, downgrade com excedentes, falha/recuperação, reversão/cancelamento, estorno e portal sem cobrança duplicada ou saldo retroativo |
| F22 e F27 | `just eval-deliveries` | Casos de revisão, desvio de escopo, ausência de evidência e revalidação |
| F64 | `just e2e-pilot` | Percurso em homologação com permissões, destinatário de teste, custos delimitados e integrações reais identificadas |

Rode primeiro o teste específico, depois as verificações pertinentes do [roteiro de validação](docs/VALIDACAO.md). Para interface, anexe capturas ou vídeo curto com asserção. Para integração, inclua falha, repetição e revogação. Para dados, comprove atualização e recuperação. Para edição apenas documental, confira referências, IDs, dependências e coerência entre arquivos e issues.

Use o [modelo de PR](.github/pull_request_template.md). Informe issue, SHA, comandos, resultado, evidências, limitações, migração e caminho de retorno. Mantenha a issue aberta se faltar critério ou prova. Não force push, publique automaticamente ou declare que um teste inexistente passou.
