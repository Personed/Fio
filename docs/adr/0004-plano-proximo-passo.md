# ADR 0004: plano editável executado por cursor durável

## Estado

Aceito na implementação inicial da F17, com interface editável inicial, retomada por checks GitHub e ações de escrita ainda pendentes.

## Contexto

O modelo pode propor passos, mas não pode decidir autorização nem executar ferramentas. Persistir somente uma proposta curta impediria revisão humana, retomada e auditoria. Executar o plano inteiro dentro de uma chamada de inferência manteria consumo ocioso durante esperas e dificultaria recuperação após queda.

## Decisão

- Persistir o plano estruturado validado na invocação, separado de prompt/raciocínio bruto. A validação recusa passos repetidos no mesmo trecho sem espera/efeito quando ação/ferramenta/alvo/revisão/prova coincidem após normalização; IDs diferentes não escondem ausência de progresso, mas reobservação após espera nomeada ou ação é permitida.
- Criar rascunho editável com revisões imutáveis, extração determinística e perguntas essenciais tipadas. Perguntar somente o necessário: ambiguidade marcada, critério/resultado essencial ausente ou urgência sem prazo explícito. Ausência de dependência é dado extraído (“nenhuma declarada”), não motivo automático de pergunta.
- Extrair somente campos explícitos de relato/transcrição confirmada: passos numerados de reprodução, resultado esperado no relato, prova exigida e marcação afirmativa de confirmação (negação/pendência não confirma). O worker reapresenta esses campos como dados externos limitados; eles orientam a proposta sem virar ferramenta, consentimento ou comando executável.
- Incluir no contexto até duas decisões humanas vigentes, não revogadas e sem `client_key`, ligadas ao objetivo ou ao projeto autorizado. O resumo contém decisão, trecho aprovado e revisão da fonte com limites curtos; é dado externo que não aumenta permissões, não executa ferramenta e não é persistido como prompt. Decisões fora de vigência, revogadas ou específicas de cliente ficam fora.
- Incluir até dois trechos curtos (`metadata.excerpt`) de fontes `file`, `document` ou `audio` pertencentes exatamente à revisão autorizada do objetivo. O trecho precisa de digest hexadecimal declarado para a versão da fonte; linhas legadas sem digest são excluídas na consulta. Ele entra com chave, origem, versão e prefixo de digest; é dado externo sem permissão adicional. Isso prova versionamento e tratamento como dado, mas ainda não é leitura/verificação integral de arquivo em repositório.
- Ativar somente por ação explícita, com resposta individual saneada para cada pergunta da revisão, rejeição de resposta ausente/chave desconhecida, limites de duração/repetição e cursor persistente que nomeia a ação do próximo passo. Respostas e uma projeção `resolved_extraction` ficam em `activation_notes`; não reescrevem retroativamente a extração nem ampliam escopo.
- Enfileirar um passo por vez. O worker não chama modelo para executar passos; esperas não consomem inferência.
- Aceitar uma condição de espera estruturada somente quando identificar `type=event`, `event=github.check_run`, `project_id`, `check_name` e `sha`. Um check GitHub normalizado precisa corresponder exatamente a projeto, nome e SHA enquanto plano e objetivo ainda estiverem na versão autorizada. Sucesso encerra a espera e enfileira o próximo passo/conclusão na mesma transação do processamento do evento; repetição não cria novo trabalho. Falha, cancelamento, timeout ou ação requerida bloqueia o passo e pausa o plano para decisão humana. Texto livre ou espera sem escopo exato permanece manual.
- Permitir inicialmente somente `project.read`. `observe`, `validate`, `verify` e `act` podem executar essa ferramenta exclusivamente como leitura para exercitar o ciclo completo; qualquer ação fora dessa fronteira bloqueia e pausa, em vez de improvisar efeito.
- Revalidar revisão do plano e versão do objetivo antes do efeito. Mudança expira a autorização.
- Usar o contador de reivindicações da fila como limite duro de repetição sem progresso persistido. Ao exceder o teto, bloquear antes de qualquer leitura/ação.
- Capturar a revisão do registry na ativação, recusar ferramenta indisponível e bloquear o efeito se a revisão mudar. Registrar auditoria em cada tentativa de `project.read` e também ao negar uma ferramenta fora da fronteira somente leitura antes do efeito.
- Interromper um plano ativo somente com motivo, pausando-o e cancelando trabalhos pendentes na mesma transação. Um efeito já confirmado não é desfeito; trabalho adicional é impedido. Trabalho atrasado em plano inativo é descartado sem erro de passo.
- Retomar somente interrupção manual válida, revalidando objetivo e ferramenta. Quando o job anterior terminou sem efeito, criar um novo job durável ligado ao anterior em vez de reabrir um estado terminal. Cancelamento é terminal e também cancela trabalhos pendentes.

## Alternativas consideradas

1. **Executar o plano inteiro na microVM de inferência.** Menos transições, mas manteria VM/modelo ativos durante espera e misturaria proposta com autorização. Rejeitada.
2. **Salvar apenas texto livre.** Mais simples, mas não seria editável/validável nem permitiria cursor seguro. Rejeitada.
3. **Permitir ações genéricas desde o início.** Aceleraria demonstração, mas contornaria políticas e prova. Rejeitada; ações ficam bloqueadas até F19/F25 integrarem permissões.
4. **Reprocessar automaticamente espera por timer.** Criaria repetição sem necessidade. Rejeitada; somente evento externo nomeado ou decisão humana explícita encerra a espera.

## Consequências e retorno

O ciclo fica auditável, recuperável, interrompível e exercitável de ponta a ponta em modo somente leitura, mas ainda não é o agente completo: perguntas pré-inferência mais completas, confirmação real de transcrição de áudio, outros eventos automáticos, ciclos realmente dinâmicos e ações de escrita autorizadas precisam evoluir; resposta repetitiva exata do modelo e repetição por crash/reivindicação de fila já têm prova orgânica/integrada com lease real. As migrações são aditivas. Planos já ativos antes da captura de revisões ficam com mapa vazio e falham fechados; a retomada exige novo rascunho/ativação autorizada, não preenchimento retroativo silencioso. Antes de uso real, reversão é remover rotas/worker e não aplicar as migrações. Depois de dados reais, não apagar planos; desligue workers, conclua ou pause planos ativos e preserve revisões para auditoria.
