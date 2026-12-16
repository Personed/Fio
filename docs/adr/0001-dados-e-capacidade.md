# ADR 0001 · Persistência e capacidade do piloto

**16 de dezembro de 2026 · Proposta para medir em F06 e revalidar em F40.**

## Decisão

Começar o SaaS com um PostgreSQL compartilhado, um serviço Rust que atende HTTP e consome a fila e armazenamento de objetos privado para evidências. Frontend estático. Inferência externa e execução isolada sob demanda. Um agente por espaço é uma identidade lógica, sem processo, banco ou conexão exclusiva por assinante.

## O que pesa

Um assinante em repouso precisa de registros persistidos. Uma execução ativa disputa CPU, memória e I/O. Compiladores, navegador de testes, contexto do modelo e vídeos têm perfis de consumo diferentes. Separar o que é reserva fixa de RAM, custo por execução e custo por volume armazenado. Não colocar o executor de código na mesma máquina do banco para economizar.

| Opção | Onde ganha | Limitação que importa ao Fio |
| --- | --- | --- |
| SQLite em WAL | Arquivo local, sem daemon. Serve para protótipo de nó único com gravações curtas | Um gravador por arquivo. Webhooks, retomadas e reservas disputam essa escrita. WAL exige processos no mesmo host. A aplicação cuidaria de todo o isolamento lógico |
| PostgreSQL compartilhado | Transações concorrentes, isolamento por linha, reservas e fila no mesmo banco | Custo fixo de serviço, cache, conexões, manutenção, WAL e recuperação. Dimensionar com carga real |
| PostgreSQL gerenciado | Pode retirar manutenção e memória do host do aplicativo | Medir tarifa mínima, latência, conexões, armazenamento, recuperação e custo de rede. A despesa continua existindo |

Escolher a segunda opção no piloto. Não implementar duas persistências em paralelo. Reabrir a decisão se a medição exigir instalação local, se o produto virar monousuário ou se nenhuma configuração compartilhada couber no limite comercial. Uma migração exigiria equivalência das invariantes de reserva, restauração e isolamento.

## Experimento F06

Estes parâmetros são **hipóteses de teste**. Nenhuma capacidade está demonstrada.

1. Usar versões fixadas e a mesma classe de disco persistente, uma vCPU e limites conjuntos de 1 GiB e 2 GiB. Registrar kernel, sistema de arquivos, CPU, versões, cgroups, swap e latência de disco. Aplicar os limites ao grupo dos serviços nativos, sem Docker. Registrar o custo do host em separado.
2. Começar com pool total de 4 conexões da aplicação, fila incluída. Testar 2 e 8 separadamente. Reservar conexões administrativas e de migração. Ponto inicial para o ensaio local de 1 GiB com 20 conexões máximas, `shared_buffers=64MB` e `work_mem=2MB`. No perfil de 2 GiB comparar também `128MB` de buffers. Não aplicar a cota do pool por cliente.
3. Manter durabilidade, coleta de estatísticas e autovacuum ativos. Medir memória total do grupo e PSS por processo, além de cache, temporários, conexões ocupadas e tempo de espera pelo pool. A soma de RSS pode contar páginas compartilhadas várias vezes. `work_mem` é um limite por operação e várias operações podem coexistir.
4. Gerar com semente fixa 100 espaços sintéticos, 300 projetos, 1.000 objetivos em espera e 100 mil eventos históricos. Nenhuma chamada a provedores. Incluir um cliente ruidoso com metade da carga e eventos duplicados. Indicar tamanho de payload e índices.
5. Medir 10 min em repouso, 15 min com 5 leituras e 2 entregas por segundo, 60 s de rajada com 20 entregas/s e 10 min de drenagem. Em uma fase distinta, acrescentar 4 consumidores de teste, iniciar reservas concorrentes, reiniciar o serviço durante processamento e simular latência externa sem prender conexão. Repetir 3 vezes por perfil e variar uma dimensão por rodada.
6. Publicar dados brutos, p50/p95/p99, pico de RAM, CPU, I/O, WAL, atraso máximo, instantes de queda e tempo de recuperação. Separar esperas por provedor dos tempos internos. Em F40 repetir com o fluxo final, retenção, cobrança e tráfego representativo do piloto.

### Execução isolada em nó separado

Seguir o [ADR 0002](0002-execucao-firecracker-kvm.md). Os limites conjuntos de 1 e 2 GiB descrevem a API, os consumidores e o banco. Não representam a memória do nó executor. Medir na mesma campanha o custo fixo do nó Linux/KVM e o custo incremental de uma microVM mínima, boot, concorrência, cancelamento, isolamento e descarte. Identificar a ausência de KVM como bloqueio de medição real. No ensaio final F40, incluir navegador, build, transcrição, espera de revisão e vídeo com retenção. Somar ambos os planos no custo por entrega aceita.

## Como decidir

O menor perfil elegível precisa passar em todas as rodadas. Metas iniciais da carga sustentada incluem p95 interno de leitura abaixo de 300 ms, confirmação durável de webhook abaixo de 1 s e início de trabalho elegível em até 5 s no p95. Após a rajada, esvaziar o atraso em até 120 s. Exigir margem de 20% sobre o pico de memória sob pressão, zero OOM, perda de evento confirmado, violação de cota ou efeito duplicado. Verificar também o p95 dos espaços pequenos. A falha em 1 GiB não impede usar 2 GiB se o segundo perfil passar.

Se ambos falharem, identificar o recurso limitante, ajustar índices, retenção, lotes e pool antes de aumentar a máquina. Se a fila dominar tempo ou I/O mesmo após ajuste, comparar separar o consumidor, mover o banco ou introduzir serviço dedicado, uma mudança por ensaio. Registrar custo total mensal e custo variável por objetivo concluído. O contrato do produto não depende de uma contagem hipotética de assinantes por servidor.

## Fontes de engenharia

- [PostgreSQL · memória por operação e buffers](https://www.postgresql.org/docs/current/runtime-config-resource.html)
- [PostgreSQL · conexões e recursos reservados](https://www.postgresql.org/docs/current/runtime-config-connection.html)
- [PostgreSQL · políticas por linha](https://www.postgresql.org/docs/current/ddl-rowsecurity.html)
- [PostgreSQL · bloqueio de linhas e consumidores de fila](https://www.postgresql.org/docs/current/sql-select.html)
- [SQLite · usos e limites de concorrência](https://www.sqlite.org/whentouse.html) e [WAL](https://www.sqlite.org/wal.html)
