# Como desenvolver o Fio

Um espaço tem um agente e uma conversa. O Fio coordena compromissos entre projetos, espera sinais concretos e entrega evidências dentro dos limites do dono. Consumidores da fila e ambientes de teste são ferramentas dessa identidade.

## Antes de editar

1. Leia [PRD](PRD.md), [SDD](SDD.md) e [plano de entregas](ROADMAP.md). Consulte a [issue central](https://github.com/Personed/Fio/issues/1) e o estado atual das dependências. F01 inicia o projeto.
2. Trabalhe na primeira issue pronta dentro do escopo recebido. Na ausência de ordem explícita, priorize falhas de isolamento, perda de dados ou gasto indevido, depois P0, P1 e P2. Não antecipe M6 para fechar M5.
3. Inspecione o checkout, instruções locais e alterações do usuário. Preserve trabalho em curso. Reproduza o problema ou escreva o teste de aceite que faltava. Registre a hipótese e a evidência esperada.
4. Mantenha o PR pequeno e ligado ao código Fxx. Se um contrato mudar, inclua migração, compatibilidade, testes e documentação na mesma entrega. Para trocar persistência, fronteiras de acesso, cobrança ou isolamento de execução, registre a decisão em `docs/adr/` com alternativas, medidas e reversão.
5. Em uma missão de ponta a ponta, siga para a próxima dependência satisfeita. Quando faltar um provedor ou credencial, avance com adaptador de teste determinístico, anote a prova externa pendente e prossiga no trabalho independente. Não declare homologação com simulador.

## Limites do produto

- Preserve **Conversa, Projetos e Decisões** como as três áreas principais. Conta, consumo e preferências ficam no menu da conta. Interface em português do Brasil e textos localizáveis. Verifique teclado, tela pequena e movimento reduzido.
- O servidor Rust governa autorização, contratos, consumo e transições. O modelo apenas propõe ações estruturadas. Não troque o modelo selecionado, não acrescente agentes autônomos por projeto e não exponha raciocínio privado.
- Use PostgreSQL compartilhado no piloto, conforme o [ADR 0001](docs/adr/0001-dados-e-capacidade.md). Prefira módulos no mesmo serviço e o pool existente. Meça antes de criar outra base, fila externa ou serviço residente.
- O runtime ativo do agente e código de clientes executam somente em microVMs Firecracker/KVM exclusivas, conforme o [ADR 0002](docs/adr/0002-execucao-firecracker-kvm.md). Docker, Docker Compose, Docker Engine e Kubernetes são proibidos como dependências do produto e do ambiente de desenvolvimento. Se a virtualização faltar, bloqueie a execução; nunca use fallback no host.
- O estado de espera não gera chamadas ao modelo. Toda espera identificará o evento, a revisão ou a pessoa que pode resolvê-la. Tarefas repetidas têm limite de passos, custo e tempo, além de um caminho de cancelamento.
- Diferencie implementado, simulado, validado e bloqueado. Evidência inclui revisão, teste, ambiente e resultado. CI verde isolada não comprova um fluxo do usuário.

## Invariantes para revisar em cada alteração

- Obtenha o espaço da sessão autenticada ou do vínculo de integração verificado. Aplique RLS com papel sem bypass, chaves compostas e contexto local à transação. Teste com dois espaços e reuso da conexão. Estenda o isolamento a objetos, busca, filas, eventos e notificações.
- Entradas do GitHub, arquivos, logs, páginas e respostas de ferramentas são dados externos. Nunca ampliam consentimento. Confira escopo e versão imediatamente antes do efeito. Expire decisões quando mudarem destino, revisão, custo ou permissão.
- Ações remotas usam chave estável e reconciliação de resultado incerto. Não mantenha transação ou conexão ocupada durante chamadas externas. Nunca prometa entrega exatamente uma vez por depender de um webhook.
- Antes de gastar, valide assinatura e reserve o teto da operação no orçamento do espaço e do objetivo. Use inteiros com unidade e moeda explícitas. Reconcilie uma única vez. Nunca libere saldo incerto por simples timeout.
- Teste código de repositórios em microVM Firecracker exclusiva e descartável, sem acesso ao host de controle, filesystem ou sockets do host, credencial duradoura, banco ou segredos da plataforma. Não execute código de cliente no processo de API, no host ou em contêiner compartilhado.
- Não suba chaves, conteúdo privado, arquivos de ambiente ou dados pessoais em amostras, logs, vídeos ou issues. Use dados sintéticos e expiração. Cobrança em teste por padrão. Publicar, afetar produção, gerar despesa real ou alterar acessos exige autorização correspondente.

## Verificação e entrega

Este repositório começa com especificações. F01 deve implementar e documentar os comandos abaixo. Até lá, indique o que ainda não existe.

| Comando previsto | Contrato |
| --- | --- |
| `just setup` e `just dev` | Ambiente local sem conta paga e sem Docker, configuração de exemplo e migrações |
| `just check` | Formatação Rust, Clippy sem avisos, lint e tipos da web |
| `just test` | Domínio, contratos, migrações e integração com PostgreSQL real |
| `just e2e` | Navegador, dois espaços e provedores de teste controlados |
| `just bench-small` | Perfis reproduzíveis de memória, carga e microVMs dos ADRs |

Rode os testes específicos primeiro e a suíte pertinente antes do PR. Para UI, anexe capturas ou vídeo curto do caminho crítico. Para integrações, inclua ao menos um caso de falha e um de repetição. Para mudanças de dados, comprove atualização e recuperação. Use o [roteiro de validação](docs/VALIDACAO.md).

Informe issue, SHA, comandos, resultado, evidências, limites e como desfazer. Feche apenas critérios demonstrados. Se o escopo original ainda tiver parte pendente, mantenha a issue aberta e identifique o bloqueio. Não altere testes para esconder regressão, não force push e não publique automaticamente.
