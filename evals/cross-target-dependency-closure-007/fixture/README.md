# Repair a cross-target dependency closure

Edit only requirements.lock. It is a deliberately incomplete synthetic PEP 508 pin projection, not an installable wheel/hash lock. Use requirements.in and the finite catalog.json as authoritative inputs; no internet, install, model calls or external tools are needed.

For each CPython target (Linux/Windows amd64, Python 3.14/3.15), evaluating the lock's PEP 508 markers must select exactly one catalog version for every reachable dependency, compatible with all applicable requirements, and no unnecessary package. Preserve the existing direct root and base pins. In candidate markers, only sys_platform and python_version may be used as marker variables; no release, machine, implementation, or other attributes. A qualified package version may be reused across targets; do not invent versions, use unpinned requirements, or add dependencies outside the graph. The Python 3.15 pair is a constraint counterexample only, not platform installation qualification.

Return the repaired requirements.lock as the sole changed file.
