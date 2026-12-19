# ADR 0002 · Execução sob demanda em Firecracker/KVM

**Decisão de arquitetura do Fio · 18 de dezembro de 2026 · Contrato v3/v5, runtime do agente, transporte em chunks, pacotes tar estáticos, artefatos confinados, runtime Node/Playwright, pipeline e importação autorizada de repositório implementados; separação física do executor e homologação externa continuam pendentes**

[SDD](../../SDD.md) · [Capacidade](0001-dados-e-capacidade.md) · [Roteiro](../../ROADMAP.md) · [Validação](../VALIDACAO.md)

## Problema

O agente precisa retomar uma entrega dias depois e lidar com código, arquivos e mídia externos. Um processo residente por assinante ampliaria o consumo ocioso. Executar conteúdo de projeto no mesmo sistema que mantém sessões, segredos e faturamento colocaria esses recursos no alcance do trabalho.

## Decisão

A identidade, o histórico, os limites e a espera pertencem ao plano de controle. Toda execução ativa do agente utiliza uma microVM Firecracker/KVM exclusiva e descartável. Código do projeto, builds, navegador de teste e processamento de mídia não confiável rodam em microVMs de trabalho distintas da VM do agente e isoladas entre operações. A comunicação entre trabalhos passa pelo controle, por referências autorizadas.

Sem Docker, Docker Compose, Docker Engine ou Kubernetes no produto, desenvolvimento, CI e implantação. A API, os consumidores, o PostgreSQL e o orquestrador são serviços nativos. Em M1, um consumidor determinístico pode importar eventos e atualizar a interface sem executar o runtime do agente. O modelo remoto continua no provedor escolhido. Uma VM ociosa não representa a identidade da pessoa.

| Componente | Responsabilidade | Limites |
| --- | --- | --- |
| Controle Rust | Sessões, RLS, orçamento, consentimento, fila, verificação, chamadas autorizadas e auditoria | Nunca interpretar comandos de projeto, executar scripts de terceiros ou montar código de cliente como programa |
| Orquestrador Rust em nó Linux/KVM separado | Conferir capacidade, criar e destruir VM, gerir canal, rede e recursos e reconciliar órfãos | Sem credenciais permanentes do cliente, acesso ao banco ou autonomia para criar efeitos externos |
| VM do agente | Receber contexto mínimo, propor plano e solicitar ferramentas tipadas | Sem executar o código do projeto, acesso livre à rede, token da instalação ou escrita direta |
| VM de trabalho | Uma tarefa delimitada de teste, compilação, edição, navegador ou mídia | Sem estado de outra execução, volume do host, socket de controle, credenciais duráveis ou acesso direto ao banco |

O formato versionado, a autenticação de curta duração, os estados e os recibos estão detalhados no [contrato do executor](../CONTRATO_EXECUTOR.md). O runtime inicial executável está em [agente Firecracker](../AGENTE_FIRECRACKER.md), e a primeira execução isolada de código de projeto está em [EXECUCAO_PROJETO](../EXECUCAO_PROJETO.md).

## Contrato e ciclo

1. O controle grava intenção, reserva e versão. O pedido autenticado contém `operation_id`, tipo, identificador opaco do espaço, geração da posse, prazo, digest do pacote de entrada, versão do perfil, digest de kernel e rootfs, limites e destinos permitidos. IDs de objeto não são credenciais.
2. O orquestrador confirma KVM, perfil, capacidade e unicidade da operação. Usa a API local do Firecracker em socket restrito, processo com `jailer` e limites de recursos. Cada execução recebe armazenamento gravável exclusivo e transitório. A imagem base é imutável; quando for grande/pré-instalada, pode ser compartilhada somente leitura por hard link desde que o dispositivo virtio seja `ro`, o arquivo local não tenha escrita e todo estado gravável fique em disco ext4 efêmero exclusivo destruído com o jail. O digest SHA-256 é calculado pelo menos uma vez por processo executor para cada imagem e pode ser reutilizado somente enquanto dispositivo, inode, tamanho e instantes de modificação/troca permanecerem idênticos; qualquer substituição ou escrita invalida o cache. Proibir restauração de memória contendo dados de outro trabalho.
3. Estabelecer canal autenticado por operação com validade curta. O convidado recebe só dados consentidos e solicita ao intermediário do controle acesso tipado. Rede bloqueada por padrão. Dependências fixadas e verificadas chegam por pacote digestado ou origem expressamente permitida. A primeira forma implementada é um tar estático de até 1 MiB transportado em chunks vsock, sem links/tipos especiais e com caminhos confinados; ele não é um gerenciador de dependências nem substitui o manifesto de fontes autorizadas. Para navegador/teste, runtimes grandes devem ser pré-instalados na imagem imutável por versão e digest, nunca baixados pela microVM. O controle mantém as credenciais e valida de novo o destino.
4. Limitar vCPU, RAM, processos, espaço, bytes de saída, rede, duração e inatividade. O controle verifica cada ação contra versão, seleção de modelo, autorização e reserva. Como uma execução ativa pode produzir pouco tráfego no canal até terminar, o teto de inatividade precisa ser compatível com o teto máximo contratado ou ser alimentado por heartbeat explícito; nunca cortar como inativa uma execução dentro do prazo. Terminar a VM ao passar para espera, ao cancelar, ao exceder limites ou ao concluir. Persistir apenas estado lógico filtrado, resultados e evidências autorizadas.
5. Ao encerrar, invalidar capacidades e remover processo, disco transitório, recursos de rede e canal. Registrar recibo com geração, consumo, motivo, horário, digest da saída e confirmação de descarte. Conciliar consumos tardios mesmo quando a resposta funcional for obsoleta. Descarte incerto retira o recurso de circulação até saneamento demonstrado.
6. Após queda, comparar inventário do nó, operações duráveis e leases. Encerrar órfãos, procurar recibos, rejeitar resultado atrasado e reconciliar antes de repetir. O retorno de um evento cria nova VM a partir do estado lógico atual, sem reaproveitar o sistema de arquivos anterior.

## Indisponibilidade e reversão

Se KVM, Firecracker, capacidade ou perfil válido faltarem, registrar causa distinta, avisar o responsável e preservar a entrega em espera ou pausa. Nunca executar no host como alternativa. A web e a leitura autorizada continuam disponíveis. Testes portáteis usam simulador de contrato, sem executar código de projeto ou runtime real.

Para reverter uma versão, suspender admissão, drenar ou cancelar, comprovar descarte, reconciliar reservas e recuperar a última combinação aprovada de orquestrador, Firecracker, kernel e rootfs. Reexecutar os casos de isolamento e retomada antes da nova admissão. Sem versão compatível, manter execução suspensa.

## Alternativas e comprovação

Processos no host e contêineres compartilham o kernel do host e descumprem a fronteira escolhida. Uma VM residente por cliente mantém recursos alocados em espera. Um executor genérico sem prova de KVM não cumpre o requisito. O custo aceito desta decisão é manter nós Linux com virtualização, imagens atualizadas, tempo de partida e capacidade monitorada.

F06 mede uma VM mínima separadamente dos perfis de 1 e 2 GiB do controle. F23 define o contrato. F50 comprova o runtime ativo em M2 antes da inferência real. F24 isola os projetos em M3. F29, F39, F40 e F64 exigem ensaio integrado, reversão, saturação e recibos reais. Medir p50/p95/p99 de espera e boot, pico de memória, utilização, densidade, custo de sucesso e de falha e tempo até descarte. Não publicar densidade por conta sem medição.

Referências do projeto Firecracker sobre [pré-requisitos e operação](https://github.com/firecracker-microvm/firecracker/blob/main/docs/getting-started.md) e [preparação do host](https://github.com/firecracker-microvm/firecracker/blob/main/docs/prod-host-setup.md).
