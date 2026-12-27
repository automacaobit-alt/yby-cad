//! A motion study can keep where parts that no joint holds go along it (`loose`: `parts`, each an
//! occurrence with the frames it moves through by step, and `values`, the joints between such
//! parts), as a simulation with contact leaves them. Older designs have none and need no rewrite:
//! their studies move the joints they key, as before. The last release warns about the newer
//! format number and opens the design with the study's joint keys; the loose parts stay where the
//! design has them there.
