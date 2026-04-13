# Slurm User Guide (Quick Start)

This guide covers the basics for submitting jobs on this cluster: what to request, how to check allocations, when to use `highp`, and common job examples.

## 1) What you need to declare

At minimum, every job should specify:
- An account/allocation (`-A <account>` or `#SBATCH -A <account>`)
- A partition if you need something specific (`-p <partition>`)
- Time limit (`-t` or `#SBATCH -t`)
- Resources (e.g., `--cpus-per-task`, `--mem`, `--gres=gpu:1`)

If you belong to multiple accounts, you must pass `-A` for every submission.

## 2) Check your allocations (accounts)

List your allocations and whether they are highp-eligible:
```bash
check_slurm_allocations.sh
```

## 3) Check partitions you can see

```bash
sinfo -s
```

Common partitions:
- `campus`: shared campus pool (`qos=campus24`)
- `pishared`: PI shared pool (`qos=pishared24`)
- `pi_<name>`: PI-owned partition (often used with `qos=highp`)

## 4) When can I use `highp`?

`highp` is only valid when your chosen account maps to a `pi_*` partition.
`highp` gives higher-priority access to PI-owned nodes with a 14-day limit.
Without `highp`, jobs are limited to 24 hours.

To check whether you have a PI account:
```bash
check_slurm_allocations.sh
```

If you have a PI account, you can submit with:
```bash
sbatch -A pi_xxxx --qos=highp your_job.sbatch
```

Check which allocations you have and whether they are highp-eligible:
```bash
check_slurm_allocations.sh
```

If a `highp` job has not started within 24 hours, check the PI partition availability:
```bash
sinfo -p pi_<name> -o "%P %a %l %D %C %m"
```

## 5) Check your jobs

```bash
squeue -u $USER
```

Detailed job info:
```bash
scontrol show job <jobid>
```

Job history:
```bash
sacct -u $USER --format=JobID,JobName,Partition,Account,AllocCPUS,State,Elapsed,ExitCode
```

## 6) Example job scripts

### A) Campus shared job (default campus QOS)
```bash
#!/bin/bash
#SBATCH -J myjob
#SBATCH -A <account>
#SBATCH -p campus
#SBATCH -t 01:00:00
#SBATCH --cpus-per-task=4
#SBATCH --mem=8G

module load <module>
./my_program
```

### B) PI shared job (pishared QOS)
```bash
#!/bin/bash
#SBATCH -J myjob
#SBATCH -A <account>
#SBATCH -p pishared
#SBATCH -t 02:00:00
#SBATCH --cpus-per-task=8
#SBATCH --mem=16G

./my_program
```

### C) PI partition with `highp`
```bash
#!/bin/bash
#SBATCH -J myjob
#SBATCH -A pi_xxxx
#SBATCH --qos=highp
#SBATCH -t 04:00:00
#SBATCH --cpus-per-task=8
#SBATCH --mem=32G

./my_program
```

### D) GPU job (example)
```bash
#!/bin/bash
#SBATCH -J gpujob
#SBATCH -A <account>
#SBATCH -p campus
#SBATCH -t 02:00:00
#SBATCH --gres=gpu:1
#SBATCH --cpus-per-task=4
#SBATCH --mem=16G

nvidia-smi
./my_gpu_program
```

## 7) Helpful commands

```bash
sinfo -o "%P %a %l %D %C %m"
squeue -u $USER -o "%.18i %.9P %.20j %.8u %.2t %.10M %.6D %R"
```

